use super::{CharacterId, PromptCatalog, PromptError, validate_set_name};
use serde::Deserialize;
use std::{fs, path::Path};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelationshipMode {
    #[default]
    Classic,
    Personal,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct SetPolicy {
    #[serde(default)]
    pub relationship_mode: RelationshipMode,
    template_set: Option<String>,
}

impl SetPolicy {
    pub(super) fn read(dir: &Path) -> Result<Self, PromptError> {
        let value: serde_json::Value = match fs::read(dir.join("info.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => return Err(error.into()),
        };
        let metadata = value.get("metadata").unwrap_or(&value);
        let policy: Self = serde_json::from_value(metadata.clone())?;
        if let Some(name) = &policy.template_set {
            validate_set_name(name)?;
        }
        Ok(policy)
    }

    pub(super) fn source<'a>(&'a self, selected: &'a str) -> &'a str {
        self.template_set.as_deref().unwrap_or(selected)
    }
}

impl PromptCatalog {
    pub fn relationship_mode(
        &self,
        character: CharacterId,
        selected: Option<&str>,
    ) -> Result<RelationshipMode, PromptError> {
        if selected.is_none() && self.list(character)?.is_empty() {
            return Ok(RelationshipMode::Classic);
        }
        let name = self.resolve_set(character, selected)?;
        Ok(self.policy(character, &name)?.relationship_mode)
    }

    pub(super) fn policy(
        &self,
        character: CharacterId,
        name: &str,
    ) -> Result<SetPolicy, PromptError> {
        validate_set_name(name)?;
        let directory = self.root.join(character.as_str());
        let policy = SetPolicy::read(&directory.join(name))?;
        if character == CharacterId::GameMaster
            && policy.relationship_mode == RelationshipMode::Personal
        {
            return Err(PromptError::InvalidSelection(format!("{character}/{name}")));
        }
        Ok(policy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{collections::BTreeMap, path::PathBuf};

    #[test]
    fn bundled_mitas_render_both_templates_with_independent_profile_modes() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("Prompts");
        let catalog = PromptCatalog::new(&root);
        for id in [
            CharacterId::Crazy,
            CharacterId::Kind,
            CharacterId::Cappie,
            CharacterId::ShortHair,
            CharacterId::Mila,
            CharacterId::Sleepy,
            CharacterId::Ghost,
            CharacterId::Creepy,
        ] {
            let base = root
                .join(id.as_str())
                .join("Default")
                .canonicalize()
                .unwrap();
            let personal = catalog.capture(id, Some("Personal")).unwrap().unwrap();
            let classic = catalog.capture(id, Some("Default")).unwrap().unwrap();
            for (name, mode, snapshot) in [
                ("Personal", RelationshipMode::Personal, personal),
                ("Default", RelationshipMode::Classic, classic),
            ] {
                assert_eq!(catalog.relationship_mode(id, Some(name)).unwrap(), mode);
                assert_eq!(snapshot.name(), name, "{id}");
                assert_eq!(snapshot.relationship_mode, mode, "{id}/{name}");
                assert_eq!(snapshot.base, base, "{id}/{name}");
                for template in ["main_template.txt", "react_template.txt"] {
                    let vars = BTreeMap::from([(
                        "relationships_enabled".into(),
                        json!(mode == RelationshipMode::Personal),
                    )]);
                    let rendered = snapshot
                        .render(vars, template)
                        .unwrap_or_else(|err| panic!("{id}/{name}/{template}: {err}"));
                    assert_eq!(rendered.set_name, name);
                    assert!(
                        !rendered.system_text().trim().is_empty(),
                        "{id}/{name}/{template}"
                    );
                }
            }
        }
    }

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let root =
                std::env::temp_dir().join(format!("prompt-selection-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&root).unwrap();
            let fixture = Self(root);
            for id in [CharacterId::Kind, CharacterId::Crazy] {
                let dir = fixture.0.join(id.as_str()).join("Default");
                fs::create_dir_all(&dir).unwrap();
                fs::write(dir.join("main_template.txt"), "[<identity.txt>]").unwrap();
                fs::write(dir.join("identity.txt"), id.as_str()).unwrap();
            }
            fixture
        }

        fn policy(&self, set: &str, value: serde_json::Value) {
            let dir = self.0.join("Kind").join(set);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("info.json"), value.to_string()).unwrap();
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn absent_mode_is_classic_but_invalid_mode_rejects_capture() {
        let fixture = Fixture::new();
        let catalog = PromptCatalog::new(&fixture.0);
        let id = CharacterId::Kind;
        let set = Some("Default");
        assert_eq!(
            catalog.relationship_mode(id, set).unwrap(),
            RelationshipMode::Classic
        );
        fixture.policy("Default", json!({"metadata": {"version": "1"}}));
        let original = catalog.capture(id, set).unwrap().unwrap();
        assert_eq!(original.relationship_mode, RelationshipMode::Classic);
        for invalid in [json!("unknown"), json!(null), json!(true)] {
            fixture.policy(
                "Default",
                json!({"metadata": {"relationship_mode": invalid}}),
            );
            assert!(catalog.relationship_mode(id, set).is_err(), "{invalid}");
            assert!(catalog.capture(id, set).is_err(), "{invalid}");
        }
    }

    #[test]
    fn template_set_is_local_to_the_character_and_does_not_inherit_mode() {
        let fixture = Fixture::new();
        let catalog = PromptCatalog::new(&fixture.0);
        let id = CharacterId::Kind;
        let set = Some("Variant");
        fixture.policy("Default", json!({"relationship_mode": "personal"}));
        fixture.policy("Variant", json!({"template_set": "Default"}));
        let snapshot = catalog.capture(id, set).unwrap().unwrap();
        assert_eq!(snapshot.relationship_mode, RelationshipMode::Classic);
        assert_eq!(snapshot.name(), "Variant");
        for source in ["../Crazy/Default", r"..\Crazy\Default", "..", "Missing"] {
            fixture.policy("Variant", json!({"template_set": source}));
            assert!(catalog.capture(id, set).is_err(), "{source}");
        }
        let rendered = snapshot
            .render(BTreeMap::new(), "main_template.txt")
            .unwrap();
        assert_eq!(rendered.system_text().trim(), id.as_str());
    }
}
