use super::*;
use crate::{
    generation_contract::{OperationPresets, PresetSelection},
    identity::CharacterId,
    interaction::TurnIntent,
};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetAssignments {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub active: Option<PresetId>,
    pub characters: BTreeMap<CharacterId, OperationPresets>,
}

impl PresetAssignments {
    pub fn resolve(&self, character: CharacterId, intent: Option<TurnIntent>) -> Option<PresetId> {
        let slots = self.characters.get(&character).copied().unwrap_or_default();
        let selection = match intent {
            Some(TurnIntent::React(_)) => slots.react,
            Some(TurnIntent::Initiate) => slots.initiate,
            None | Some(TurnIntent::Reply(_)) => slots.reply,
        };
        match selection {
            PresetSelection::Active => self.active,
            PresetSelection::Specific(id) => Some(id),
        }
    }

    fn reassign(&mut self, deleted: PresetId, replacement: Option<PresetId>) {
        if self.active == Some(deleted) {
            self.active = replacement;
        }
        self.characters.retain(|_, slots| {
            for slot in [&mut slots.reply, &mut slots.react, &mut slots.initiate] {
                if *slot == PresetSelection::Specific(deleted) {
                    *slot = replacement.map_or(PresetSelection::Active, PresetSelection::Specific);
                }
            }
            *slots != OperationPresets::default()
        });
    }

    fn ids(&self) -> impl Iterator<Item = PresetId> + '_ {
        self.active
            .into_iter()
            .chain(self.characters.values().flat_map(|slots| {
                [slots.reply, slots.react, slots.initiate]
                    .into_iter()
                    .filter_map(|s| match s {
                        PresetSelection::Active => None,
                        PresetSelection::Specific(id) => Some(id),
                    })
            }))
    }
}

impl StoredPresets {
    pub(super) fn initial(next: u32, runtime: &BTreeMap<PresetId, GenerationPreset>) -> Self {
        let mut stored = Self::empty(next);
        stored.assignments.active = runtime.get_key_value(&PresetId(0)).map(|(&id, _)| id);
        stored
    }

    pub(super) fn check_routes(
        &self,
        runtime: &BTreeMap<PresetId, GenerationPreset>,
    ) -> Result<(), PresetCatalogError> {
        for id in self.assignments.ids() {
            if !runtime.contains_key(&id)
                && !self
                    .entries
                    .get(&id)
                    .is_some_and(|r| !matches!(r.definition, PresetDefinition::Unconfigured))
            {
                return Err(PresetCatalogError::Invalid(format!(
                    "assigned preset {} is missing or unconfigured",
                    id.0
                )));
            }
        }
        Ok(())
    }

    pub(super) fn remove(
        &mut self,
        id: PresetId,
        runtime: &BTreeMap<PresetId, GenerationPreset>,
    ) -> Result<(), PresetCatalogError> {
        if runtime.contains_key(&id) {
            return Err(PresetCatalogError::RuntimeOnly(id));
        }
        self.entries
            .remove(&id)
            .ok_or(PresetCatalogError::NotFound(id))?;
        self.order.retain(|entry| *entry != id);
        for record in self.entries.values_mut() {
            record
                .resilience
                .fallbacks
                .retain(|fallback| fallback.preset_id != id);
        }
        self.check_routes(runtime)
    }
}

impl PresetCatalog {
    pub(crate) fn assigned_model(
        &self,
        character: CharacterId,
        intent: Option<TurnIntent>,
    ) -> (
        Option<PresetId>,
        Result<Option<GenerationPreset>, PresetCatalogError>,
    ) {
        let state = self.state.read().expect("preset catalog poisoned");
        let id = state.stored.assignments.resolve(character, intent);
        (
            id,
            match id {
                Some(id) => self.materialize(&state, id),
                None => Ok(None),
            },
        )
    }

    pub(crate) fn commit_assignments(
        &self,
        assignments: PresetAssignments,
        deletion: Option<(PresetId, Option<PresetId>, u64)>,
    ) -> Result<PresetAssignments, PresetCatalogError> {
        let mut state = self.state.write().expect("preset catalog poisoned");
        let mut next = state.stored.clone();
        if let Some((id, replacement, revision)) = deletion {
            let configured = next.effective_order().into_iter().filter(|key| {
                !matches!(next.entries[key].definition, PresetDefinition::Unconfigured)
            });
            if revision != state.revision || Self::replacement_for(id, configured) != replacement {
                return Err(PresetCatalogError::Invalid(
                    "preset deletion plan is stale".into(),
                ));
            }
            next.assignments.reassign(id, replacement);
            next.remove(id, &state.runtime)?;
        } else {
            next.assignments = assignments;
            next.check_routes(&state.runtime)?;
        }
        self.persist(&state.stored, &next, None)?;
        self.publish(&mut state, next);
        if let Some((id, _, _)) = deletion {
            self.rotations
                .lock()
                .expect("preset rotations poisoned")
                .remove(&id);
        }
        Ok(state.stored.assignments.clone())
    }
}
