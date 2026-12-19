use super::{AppSettings, PresetId, SettingsError, SettingsOwner};
use crate::{
    generation::{PresetAssignments, PresetCatalog},
    identity::CharacterId,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresetDeletion {
    pub id: PresetId,
    pub replacement: Option<PresetId>,
    pub catalog_revision: u64,
    pub settings_revision: u64,
}

impl AppSettings {
    pub(crate) fn assignments(&self) -> PresetAssignments {
        PresetAssignments {
            active: self.presets.active,
            characters: CharacterId::ALL
                .into_iter()
                .filter_map(|character| {
                    let slots = self.characters.for_character(character).presets;
                    (slots != Default::default()).then_some((character, slots))
                })
                .collect(),
        }
    }

    pub(crate) fn project_assignments(&mut self, assignments: &PresetAssignments) {
        self.presets.active = assignments.active;
        for character in CharacterId::ALL {
            self.characters.for_character_mut(character).presets = assignments
                .characters
                .get(&character)
                .copied()
                .unwrap_or_default();
        }
    }
}

impl SettingsOwner {
    pub(crate) fn bind_catalog(&self, catalog: Arc<PresetCatalog>) {
        let mut state = self.state.lock().expect("settings mutex poisoned");
        let routes = catalog.observe().borrow().assignments.clone();
        let snapshot = Arc::make_mut(&mut state.snapshot);
        snapshot.values.project_assignments(&routes);
        self.catalog
            .set(catalog)
            .expect("preset catalog already bound");
        self.updates.send_replace(Arc::clone(&state.snapshot));
    }

    pub(crate) fn delete_preset(&self, plan: PresetDeletion) -> Result<(), SettingsError> {
        self.try_change_owned(
            Some(plan.settings_revision),
            None,
            false,
            Some(plan),
            |_| Ok(()),
        )?;
        Ok(())
    }
}
