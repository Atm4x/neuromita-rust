//! Revision-fenced editing projection for the independently selected character.
use super::state::{Connection, State};
use crate::desktop_common::contracts::Command;
use neuromita::{
    character::CharacterId,
    presentation::{CharacterDebugField, ConversationHistoryPage},
    prompts::PromptSetInfo,
    settings::{
        CharacterSettings, OperationPresets, PersistenceState, PresetSelection, SettingsSnapshot,
    },
};
use rune::TextEdit;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Prompt,
    Common,
    Reply,
    React,
    Initiate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HistoryPending {
    Read(u64),
    Preview(u64),
    Apply(u64),
    Export(u64),
}
impl HistoryPending {
    pub(super) fn action_ticket(self) -> Option<u64> {
        match self {
            Self::Read(_) => None,
            Self::Preview(ticket) | Self::Apply(ticket) | Self::Export(ticket) => Some(ticket),
        }
    }
}

pub struct HistoryDraft {
    pub page: Option<Box<ConversationHistoryPage>>,
    pub actions: super::character_history_actions::HistoryActions,
    pub pending: Option<HistoryPending>,
    pub error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProfilePending {
    Submitting(uuid::Uuid),
    Persisting { revision: u64, retry_ticket: Option<uuid::Uuid> },
}

pub struct CharactersUi {
    pub selected: CharacterId,
    pub search: TextEdit,
    pub prompt_sets: Vec<PromptSetInfo>,
    pub draft: CharacterSettings,
    baseline: Option<CharacterSettings>,
    revision: u64,
    pending: Option<ProfilePending>,
    pub retry: bool,
    pub conflict: bool,
    pub error: Option<String>,
    pub split: bool,
    pub menu: Option<Choice>,
    pub sidebar_ratio: f32,
    pub visited: bool,
    pub debug: Option<(CharacterId, Vec<CharacterDebugField>, Option<String>)>,
    pub history: Option<HistoryDraft>,
    pub memory: Option<super::character_memory::MemoryDialog>,
    pub(super) inspector: Option<super::character_inspector::InspectorUi>,
    pub graph_reindex: bool,
    pub(super) history_ticket: u64,
}
impl Default for CharactersUi {
    fn default() -> Self {
        Self {
            selected: CharacterId::Crazy,
            search: TextEdit::new(""),
            prompt_sets: Vec::new(),
            draft: Default::default(),
            baseline: None,
            revision: 0,
            pending: None,
            retry: false,
            conflict: false,
            error: None,
            split: false,
            menu: None,
            sidebar_ratio: 0.25,
            visited: false,
            debug: None,
            history: None,
            memory: None,
            inspector: None,
            graph_reindex: false,
            history_ticket: 0,
        }
    }
}
impl CharactersUi {
    pub fn dirty(&self) -> bool {
        self.baseline.as_ref().is_some_and(|b| b != &self.draft)
    }
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }
    pub fn ready(&self) -> bool {
        self.baseline.is_some()
    }
    pub fn load(&mut self, snapshot: &SettingsSnapshot) {
        let current = snapshot
            .values
            .characters
            .for_character(self.selected)
            .clone();
        self.split = current.presets.reply != current.presets.react
            || current.presets.reply != current.presets.initiate;
        self.draft = current.clone();
        self.baseline = Some(current);
        self.revision = snapshot.revision;
        self.pending = None;
        self.retry = false;
        self.conflict = false;
        self.error = None;
        self.menu = None;
    }
    pub fn observe(&mut self, snapshot: &SettingsSnapshot, sets: Vec<PromptSetInfo>) -> bool {
        let sets_changed = self.prompt_sets != sets;
        if sets_changed {
            self.prompt_sets = sets;
        }
        let current = snapshot.values.characters.for_character(self.selected);
        if self.pending.is_some() {
            return self.reconcile_persistence(snapshot) || sets_changed;
        }
        if self.baseline.as_ref() == Some(current) {
            // Rebase the next command's CAS revision without resetting an unrelated local
            // editor or its open menu. This revision is not a displayed value.
            self.revision = snapshot.revision;
            let conflict_cleared = std::mem::take(&mut self.conflict);
            return conflict_cleared || sets_changed;
        }
        if !self.dirty() {
            self.load(snapshot);
            return true;
        }
        if !self.conflict {
            self.conflict = true;
            return true;
        }
        sets_changed
    }
    pub fn available_sets(&self) -> impl Iterator<Item = &PromptSetInfo> {
        self.prompt_sets
            .iter()
            .filter(|set| set.character == self.selected)
    }
    pub fn effective_prompt(&self) -> Option<&PromptSetInfo> {
        if let Some(name) = self.draft.prompt_set.as_deref() {
            self.available_sets().find(|set| set.name == name)
        } else {
            self.available_sets()
                .find(|set| set.name.eq_ignore_ascii_case("Default"))
                .or_else(|| self.available_sets().next())
        }
    }
    pub fn choose_prompt(&mut self, name: String) {
        if !self.pending() && self.available_sets().any(|set| set.name == name) {
            self.draft.prompt_set = Some(name);
            self.menu = None;
            self.error = None;
        }
    }
    pub fn selection(&self, choice: Choice) -> PresetSelection {
        match choice {
            Choice::Common | Choice::Reply => self.draft.presets.reply,
            Choice::React => self.draft.presets.react,
            Choice::Initiate => self.draft.presets.initiate,
            Choice::Prompt => unreachable!(),
        }
    }
    pub fn choose_preset(&mut self, choice: Choice, value: PresetSelection) {
        if self.pending() {
            return;
        }
        match choice {
            Choice::Common => {
                self.draft.presets = OperationPresets {
                    reply: value,
                    react: value,
                    initiate: value,
                }
            }
            Choice::Reply => self.draft.presets.reply = value,
            Choice::React => self.draft.presets.react = value,
            Choice::Initiate => self.draft.presets.initiate = value,
            Choice::Prompt => return,
        }
        self.menu = None;
        self.error = None;
    }
    pub fn toggle_split(&mut self) {
        if self.pending() {
            return;
        }
        self.split = !self.split;
        if !self.split {
            self.choose_preset(Choice::Common, self.draft.presets.reply);
        }
    }
    pub fn close_popups(&mut self) {
        self.menu = None;
        self.history = None;
        self.memory = None;
        self.inspector = None;
    }
    pub fn interrupted(&mut self) {
        self.graph_reindex = false;
        self.pending = None;
        self.retry = false;
        self.close_popups();
    }
    fn reconcile_persistence(&mut self, snapshot: &SettingsSnapshot) -> bool {
        let Some(ProfilePending::Persisting { revision, retry_ticket: None }) = self.pending else { return false; };
        if snapshot.revision < revision { return false; }
        if snapshot.values.characters.for_character(self.selected) != &self.draft {
            self.pending = None;
            self.retry = false;
            self.conflict = true;
            return true;
        }
        if snapshot.persisted_revision.is_some_and(|r| r >= revision)
            || matches!(snapshot.persistence, PersistenceState::Saved(r) if r >= revision) {
            self.load(snapshot);
            return true;
        }
        match &snapshot.persistence {
            PersistenceState::Failed { revision: failed, error } if *failed >= revision => {
                let error = error.to_string();
                let changed = !self.retry || self.error.as_deref() != Some(error.as_str());
                self.retry = true;
                self.error = Some(error);
                changed
            }
            PersistenceState::Pending if self.retry => {
                self.retry = false;
                self.error = None;
                true
            }
            _ => false,
        }
    }

    pub fn receipt(&mut self, ticket: uuid::Uuid, character: CharacterId, result: Result<u64, String>, snapshot: Option<&SettingsSnapshot>) -> bool {
        if character != self.selected { return false; }
        match self.pending {
            Some(ProfilePending::Submitting(expected)) if expected == ticket => {
                match result {
                    Ok(revision) => {
                        self.pending = Some(ProfilePending::Persisting { revision, retry_ticket: None });
                        if let Some(snapshot) = snapshot { self.reconcile_persistence(snapshot); }
                    }
                    Err(error) => {
                        self.pending = None;
                        self.retry = false;
                        if let Some(snapshot) = snapshot { self.observe(snapshot, self.prompt_sets.clone()); }
                        self.error = Some(error);
                    }
                }
                true
            }
            Some(ProfilePending::Persisting { revision, retry_ticket: Some(expected) }) if expected == ticket => {
                self.pending = Some(ProfilePending::Persisting { revision, retry_ticket: None });
                if let Err(error) = result {
                    if let Some(snapshot) = snapshot { self.reconcile_persistence(snapshot); }
                    if self.pending.is_some() { self.retry = true; }
                    self.error = Some(error);
                }
                // A successful retry must wait for the fresh administration observation
                // after the command. The preceding Failed snapshot is not the retry result.
                true
            }
            _ => false,
        }
    }
    pub fn debug_result(
        &mut self,
        character: CharacterId,
        fields: Vec<CharacterDebugField>,
        error: Option<String>,
    ) -> bool {
        if self.selected != character {
            return false;
        }
        let result = Some((character, fields, error));
        if self.debug == result {
            return false;
        }
        self.debug = result;
        true
    }
    pub fn history_result(
        &mut self,
        ticket: u64,
        character: CharacterId,
        result: Result<Box<ConversationHistoryPage>, String>,
    ) -> bool {
        if self.selected != character {
            return false;
        }
        let Some(history) = self.history.as_mut().filter(|h| h.pending == Some(HistoryPending::Read(ticket))) else {
            return false;
        };
        history.pending = None;
        match result {
            Ok(page) if page.character == character => {
                history.page = Some(page);
                history.actions.reset();
                history.error = None;
            }
            Ok(_) => history.error = Some("History identity mismatch".into()),
            Err(e) => history.error = Some(e),
        }
        true
    }
}
impl State {
    pub fn characters_live(&self) -> bool {
        !self.preview
            && matches!(self.connection, Connection::Connected(_))
            && self.settings.as_ref().is_some_and(|s| !s.closed)
    }
    pub fn characters_enter(&mut self) {
        if !self.characters_ui.visited {
            self.characters_ui.visited = true;
            if !self.characters_ui.dirty()
                && !self.characters_ui.pending()
                && let Some(selection) = self.selection
            {
                self.characters_ui.selected = selection.character;
                if let Some(snapshot) = &self.settings {
                    self.characters_ui.load(snapshot);
                }
            }
        }
        if self.characters_live() {
            self.dispatch(Command::DebugSelect(self.characters_ui.selected));
        }
    }
    pub fn character_select(&mut self, id: CharacterId) {
        if id == self.characters_ui.selected {
            return;
        }
        if self.characters_ui.dirty() || self.characters_ui.pending() {
            self.characters_ui.error = Some(self.t(neuromita::localization::i18n(
                "settings.characters.discard-first",
                "Сохраните или отмените изменения перед выбором другой Миты.",
            )));
            return;
        }
        let Some(snapshot) = self.settings.as_ref() else {
            return;
        };
        self.characters_ui.selected = id;
        self.characters_ui.close_popups();
        self.characters_ui.debug = None;
        self.characters_ui.load(snapshot);
        if self.characters_live() {
            self.dispatch(Command::DebugSelect(id));
        }
    }
    pub fn character_discard(&mut self) {
        if !self.characters_ui.pending()
            && let Some(snapshot) = &self.settings
        {
            self.characters_ui.load(snapshot);
        }
    }
    pub fn character_save(&mut self) {
        if !self.characters_live() {
            return;
        }
        let ui = &self.characters_ui;
        if ui.pending() {
            if let Some(ProfilePending::Persisting { revision, retry_ticket: None }) = ui.pending
                && ui.retry {
                let ticket = uuid::Uuid::new_v4();
                if self.dispatch(Command::RetryCharacterProfileSaveAt(ticket, ui.selected, revision, ui.draft.clone())) {
                    self.characters_ui.pending = Some(ProfilePending::Persisting { revision, retry_ticket: Some(ticket) });
                    self.characters_ui.retry = false;
                    self.characters_ui.error = None;
                }
            }
            return;
        }
        if !ui.dirty() || ui.conflict || self.settings_locked() {
            return;
        }
        let revision = ui.revision;
        let character = ui.selected;
        let draft = ui.draft.clone();
        let ticket = uuid::Uuid::new_v4();
        if self.dispatch(Command::SaveCharacterProfileAt(ticket, character, revision, draft)) {
            self.characters_ui.pending = Some(ProfilePending::Submitting(ticket));
            self.characters_ui.error = None;
            self.characters_ui.menu = None;
        }
    }
    pub fn character_history(&mut self, offset: usize, refresh: bool) {
        if !self.characters_live() {
            return;
        }
        if self
            .characters_ui
            .history
            .as_ref()
            .is_some_and(|h| h.pending.is_some() || !h.actions.browse())
        {
            return;
        }
        let ui = &mut self.characters_ui;
        let fence = if refresh {
            None
        } else {
            ui.history
                .as_ref()
                .and_then(|h| h.page.as_ref())
                .map(|p| (p.at, p.selection))
        };
        ui.history_ticket = ui.history_ticket.wrapping_add(1);
        let ticket = ui.history_ticket;
        let character = ui.selected;
        let history = ui.history.get_or_insert(HistoryDraft {
            page: None,
            actions: Default::default(),
            pending: None,
            error: None,
        });
        history.pending = Some(HistoryPending::Read(ticket));
        history.error = None;
        if !self.dispatch(Command::ReadCharacterHistory(
            ticket, character, fence, offset,
        )) {
            let history = self.characters_ui.history.as_mut().unwrap();
            history.pending = None;
            history.error = self.error.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neuromita::generation::PresetId;
    #[test]
    fn draft_rebases_unrelated_updates_but_never_overwrites_same_profile() {
        let mut snapshot = (*super::super::settings_state::fixture()).clone();
        let mut ui = CharactersUi::default();
        ui.observe(&snapshot, Vec::new());
        ui.choose_preset(Choice::Common, PresetSelection::Specific(PresetId(2)));
        snapshot.revision += 1;
        snapshot.values.voice.in_game = !snapshot.values.voice.in_game;
        ui.observe(&snapshot, Vec::new());
        assert!(!ui.conflict);
        assert_eq!(ui.revision, snapshot.revision);
        assert!(ui.dirty());
        snapshot.revision += 1;
        snapshot.values.characters.crazy.prompt_set = Some("external".into());
        ui.observe(&snapshot, Vec::new());
        assert!(ui.conflict);
        assert_eq!(ui.draft.prompt_set, None);
        ui.load(&snapshot);
        assert!(!ui.conflict);
        assert!(!ui.dirty());
        assert_eq!(ui.draft.prompt_set.as_deref(), Some("external"));
    }
    #[test]
    fn unchanged_character_rebases_without_resetting_local_menu() {
        let mut snapshot = (*super::super::settings_state::fixture()).clone();
        let mut ui = CharactersUi::default();
        ui.load(&snapshot);
        ui.menu = Some(Choice::Prompt);
        ui.error = Some("local feedback".into());
        snapshot.revision += 1;
        snapshot.values.voice.in_game = !snapshot.values.voice.in_game;
        assert!(!ui.observe(&snapshot, Vec::new()));
        assert_eq!(ui.revision, snapshot.revision);
        assert_eq!(ui.menu, Some(Choice::Prompt));
        assert_eq!(ui.error.as_deref(), Some("local feedback"));
        snapshot.revision += 1;
        snapshot.values.characters.crazy.prompt_set = Some("external".into());
        assert!(ui.observe(&snapshot, Vec::new()));
        assert!(ui.menu.is_none());
        assert_eq!(ui.draft.prompt_set.as_deref(), Some("external"));
    }
    #[test]
    fn save_waits_for_durable_revision_and_keeps_split_behavior() {
        let mut snapshot = (*super::super::settings_state::fixture()).clone();
        let mut ui = CharactersUi::default();
        ui.load(&snapshot);
        ui.toggle_split();
        ui.choose_preset(Choice::React, PresetSelection::Specific(PresetId(2)));
        assert!(ui.dirty());
        let ticket = uuid::Uuid::new_v4();
        ui.pending = Some(ProfilePending::Submitting(ticket));
        snapshot.revision += 1;
        snapshot.values.characters.crazy = ui.draft.clone();
        snapshot.persistence = PersistenceState::Pending;
        ui.observe(&snapshot, Vec::new());
        assert!(ui.pending());
        assert!(ui.receipt(ticket, ui.selected, Ok(snapshot.revision), Some(&snapshot)));
        assert!(ui.dirty());
        snapshot.persistence = PersistenceState::Failed {
            revision: snapshot.revision,
            error: neuromita::settings::SettingsError::Storage("fixture".into()),
        };
        ui.observe(&snapshot, Vec::new());
        assert!(ui.pending() && ui.retry);
        snapshot.persistence = PersistenceState::Saved(snapshot.revision);
        ui.observe(&snapshot, Vec::new());
        assert!(!ui.pending() && !ui.dirty() && ui.split);
        ui.toggle_split();
        assert_eq!(ui.draft.presets.reply, ui.draft.presets.react);
        assert!(ui.dirty());
    }
    #[test]
    fn profile_receipt_and_durable_observation_are_independently_fenced() {
        let mut snapshot = (*super::super::settings_state::fixture()).clone();
        let mut ui = CharactersUi::default();
        ui.load(&snapshot);
        ui.choose_preset(Choice::Common, PresetSelection::Specific(PresetId(2)));
        let ticket = uuid::Uuid::new_v4();
        ui.pending = Some(ProfilePending::Submitting(ticket));
        snapshot.revision += 1;
        snapshot.values.characters.crazy = ui.draft.clone();
        snapshot.persisted_revision = Some(snapshot.revision);
        snapshot.persistence = PersistenceState::Saved(snapshot.revision);
        ui.observe(&snapshot, vec![]);
        assert!(ui.pending() && ui.dirty(), "matching disk state does not acknowledge the command");
        assert!(!ui.receipt(uuid::Uuid::new_v4(), ui.selected, Ok(snapshot.revision), Some(&snapshot)));
        assert!(ui.receipt(ticket, ui.selected, Ok(snapshot.revision), Some(&snapshot)));
        assert!(!ui.pending() && !ui.dirty());
        assert!(!ui.receipt(ticket, ui.selected, Err("late".into()), Some(&snapshot)));

        ui.choose_preset(Choice::Common, PresetSelection::Specific(PresetId(3)));
        let second = uuid::Uuid::new_v4();
        ui.pending = Some(ProfilePending::Submitting(second));
        let accepted = snapshot.revision + 1;
        assert!(ui.receipt(second, ui.selected, Ok(accepted), Some(&snapshot)));
        assert!(ui.pending());
        snapshot.revision = accepted;
        snapshot.values.characters.crazy = ui.draft.clone();
        snapshot.persistence = PersistenceState::Failed { revision: accepted, error: neuromita::settings::SettingsError::Storage("fixture".into()) };
        ui.observe(&snapshot, vec![]);
        assert!(ui.retry);
        let retry = uuid::Uuid::new_v4();
        ui.pending = Some(ProfilePending::Persisting { revision: accepted, retry_ticket: Some(retry) });
        ui.retry = false;
        assert!(!ui.receipt(second, ui.selected, Ok(accepted), Some(&snapshot)));
        assert!(ui.receipt(retry, ui.selected, Ok(accepted), Some(&snapshot)));
        assert!(ui.pending() && !ui.retry, "old failure is not a retry observation");
        snapshot.revision += 1;
        snapshot.values.characters.crazy.prompt_set = Some("superseding edit".into());
        snapshot.persisted_revision = Some(snapshot.revision);
        snapshot.persistence = PersistenceState::Saved(snapshot.revision);
        ui.observe(&snapshot, vec![]);
        assert!(!ui.pending() && ui.conflict && ui.dirty());
    }
    #[test]
    fn profile_interruption_retires_receipt_but_preserves_draft() {
        let snapshot=super::super::settings_state::fixture();
        let mut ui=CharactersUi::default();
        ui.load(&snapshot);
        ui.choose_preset(Choice::Common, PresetSelection::Specific(PresetId(2)));
        let ticket=uuid::Uuid::new_v4();
        ui.pending=Some(ProfilePending::Submitting(ticket));
        let draft=ui.draft.clone();
        ui.interrupted();
        assert!(!ui.pending() && ui.dirty());
        assert_eq!(ui.draft,draft);
        assert!(!ui.receipt(ticket,ui.selected,Ok(snapshot.revision+1),Some(&snapshot)));
    }

}
