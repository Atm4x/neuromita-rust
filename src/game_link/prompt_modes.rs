use crate::{
    generation::PresetCatalogSnapshot,
    identity::CharacterId,
    prompts::{PromptCatalog, RelationshipMode},
};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    io,
    sync::{Arc, RwLock},
};

#[derive(Clone, Debug, Default)]
pub(super) struct Snapshot {
    pub revision: u64,
    pub personal: BTreeSet<CharacterId>,
    unavailable: BTreeSet<CharacterId>,
}

impl Snapshot {
    fn resolve(catalog: Option<&PromptCatalog>, presets: &PresetCatalogSnapshot) -> Self {
        let mut result = Self {
            revision: presets.revision,
            ..Self::default()
        };
        for character in CharacterId::ALL {
            if character == CharacterId::GameMaster || character.runtime_profile().visual_novel {
                continue;
            }
            let selected = presets
                .assignments
                .prompt_sets
                .get(&character)
                .map(String::as_str);
            match catalog.map(|catalog| catalog.relationship_mode(character, selected)) {
                Some(Ok(RelationshipMode::Personal)) => {
                    result.personal.insert(character);
                }
                Some(Ok(RelationshipMode::Classic)) => {}
                None if selected.is_none() => {}
                _ => {
                    result.unavailable.insert(character);
                }
            }
        }
        result
    }

    pub fn allows_access(&self, wire: &Value) -> bool {
        // Reservations made before a profile switch still need a terminal receipt.
        matches!(wire["phase"].as_str(), Some("confirm" | "cancel"))
            || wire["character"]
                .as_str()
                .and_then(CharacterId::parse)
                .is_some_and(|id| self.personal.contains(&id))
    }

    pub fn personal_for(&self, id: CharacterId) -> Result<bool, String> {
        if self.unavailable.contains(&id) {
            return Err(format!("invalid or missing prompt set for {id}"));
        }
        Ok(self.personal.contains(&id))
    }
}

pub(crate) struct PromptModes {
    catalog: Option<Arc<PromptCatalog>>,
    current: RwLock<Arc<Snapshot>>,
}

impl PromptModes {
    pub(crate) fn new(catalog: Option<Arc<PromptCatalog>>) -> Self {
        Self {
            catalog,
            current: RwLock::default(),
        }
    }

    pub(super) fn current(&self) -> Arc<Snapshot> {
        self.current.read().expect("prompt modes poisoned").clone()
    }

    pub(super) async fn refresh(
        &self,
        presets: Arc<PresetCatalogSnapshot>,
    ) -> io::Result<Arc<Snapshot>> {
        let catalog = self.catalog.clone();
        let next =
            tokio::task::spawn_blocking(move || Snapshot::resolve(catalog.as_deref(), &presets))
                .await
                .map_err(io::Error::other)?;
        let next = Arc::new(next);
        *self.current.write().expect("prompt modes poisoned") = next.clone();
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use CharacterId::{Crazy, Kind};
    use serde_json::json;
    use std::{fs, path::PathBuf};
    use uuid::Uuid;

    struct Profiles(PathBuf);

    impl Profiles {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("prompt-modes-{}", Uuid::new_v4()));
            fs::create_dir(&root).unwrap();
            let profiles = Self(root);
            for (id, name) in [(Kind, "Default"), (Crazy, "Default"), (Kind, "Personal")] {
                let dir = profiles.0.join(id.as_str()).join(name);
                fs::create_dir_all(&dir).unwrap();
                fs::write(dir.join("main_template.txt"), "test").unwrap();
                if name == "Personal" {
                    fs::write(
                        dir.join("info.json"),
                        r#"{"metadata":{"relationship_mode":"personal"}}"#,
                    )
                    .unwrap();
                }
            }
            profiles
        }

        fn modes(&self) -> PromptModes {
            PromptModes::new(Some(Arc::new(PromptCatalog::new(self.0.clone()))))
        }
    }

    impl Drop for Profiles {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn presets(revision: u64, kind: &str) -> Arc<PresetCatalogSnapshot> {
        let mut snapshot = PresetCatalogSnapshot {
            assignments: Default::default(),
            revision,
            entries: Default::default(),
            order: Vec::new(),
        };
        snapshot.assignments.prompt_sets.insert(Kind, kind.into());
        Arc::new(snapshot)
    }

    #[tokio::test]
    async fn refresh_publishes_an_immutable_snapshot_for_each_selection() {
        let profiles = Profiles::new();
        let modes = profiles.modes();
        let initial = modes.current();
        assert!(initial.personal.is_empty());
        let personal = modes.refresh(presets(7, "Personal")).await.unwrap();
        assert!(Arc::ptr_eq(&personal, &modes.current()));
        assert_eq!(personal.revision, 7);
        assert_eq!(personal.personal, BTreeSet::from([Kind]));
        assert_eq!(personal.personal_for(Kind), Ok(true));
        assert_eq!(personal.personal_for(Crazy), Ok(false));
        let classic = modes.refresh(presets(8, "Default")).await.unwrap();
        assert!(Arc::ptr_eq(&classic, &modes.current()));
        assert_eq!(classic.revision, 8);
        assert_eq!(classic.personal_for(Kind), Ok(false));
        assert_eq!(classic.personal_for(Crazy), Ok(false));
        assert_eq!(personal.personal_for(Kind), Ok(true));
    }

    #[tokio::test]
    async fn wire_claims_cannot_enable_player_access() {
        let profiles = Profiles::new();
        let snapshot = profiles
            .modes()
            .refresh(presets(1, "Personal"))
            .await
            .unwrap();
        let mut wire = json!({"command":"player_access","character":"Kind"});
        assert!(snapshot.allows_access(&wire));
        wire["personal"] = json!(true);
        wire["player_access"] = json!({"character":"Kind"});
        for character in [json!("Crazy"), json!("unknown"), Value::Null] {
            wire["character"] = character;
            wire["phase"] = Value::Null;
            assert!(!snapshot.allows_access(&wire));
            wire["phase"] = json!("reserve");
            assert!(!snapshot.allows_access(&wire));
        }
    }

    #[tokio::test]
    async fn unavailable_selection_revokes_access_without_becoming_classic() {
        let profiles = Profiles::new();
        let modes = profiles.modes();
        modes.refresh(presets(1, "Personal")).await.unwrap();
        let missing = modes.refresh(presets(2, "Missing")).await.unwrap();
        let offline = PromptModes::new(None)
            .refresh(presets(3, "Personal"))
            .await
            .unwrap();
        for snapshot in [missing, offline] {
            assert!(snapshot.personal_for(Kind).is_err());
            assert_eq!(snapshot.personal_for(Crazy), Ok(false));
            assert!(!snapshot.allows_access(&json!({"character":"Kind","phase":"reserve"})));
        }
    }

    #[tokio::test]
    async fn switching_to_classic_keeps_reservation_completion_phases_open() {
        let profiles = Profiles::new();
        let modes = profiles.modes();
        let personal = modes.refresh(presets(1, "Personal")).await.unwrap();
        let mut wire = json!({
            "command":"player_access", "character":"Kind",
            "phase":"reserve", "operation":Uuid::new_v4()
        });
        assert!(personal.allows_access(&wire));
        let classic = modes.refresh(presets(2, "Default")).await.unwrap();
        assert!(!classic.allows_access(&wire));
        for phase in ["confirm", "cancel"] {
            wire["phase"] = json!(phase);
            assert!(classic.allows_access(&wire));
        }
    }
}
