use super::ActorKey;
use crate::{
    identity::{ActorId, CharacterId, SessionId},
    memory::MemoryChange,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use crate::character_state::{CharacterBehavior, CharacterStateDelta, CharacterWorkingState};

/// Why one instance exists in a session.
///
/// The primary instance is the one that template-addressed APIs, settings and
/// the single-character interface resolve to. A session has at most one primary
/// instance per template, while ordinary instances of the same template may
/// coexist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActorRole {
    Primary,
    Instance,
}

/// Canonical binding of an instance key to its character template.
///
/// The timeline resolves the binding before an owner exists, so the fields stay
/// private and callers read them through accessors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterOwner {
    key: ActorKey,
    template: CharacterId,
    role: ActorRole,
}

impl CharacterOwner {
    pub(crate) fn primary(key: ActorKey, template: CharacterId) -> Self {
        Self {
            key,
            template,
            role: ActorRole::Primary,
        }
    }

    pub(crate) fn instance(key: ActorKey, template: CharacterId) -> Self {
        Self {
            key,
            template,
            role: ActorRole::Instance,
        }
    }

    pub fn key(&self) -> ActorKey {
        self.key
    }

    pub fn session(&self) -> SessionId {
        self.key.session
    }

    pub fn actor(&self) -> ActorId {
        self.key.actor
    }

    pub fn template(&self) -> CharacterId {
        self.template
    }

    pub fn role(&self) -> ActorRole {
        self.role
    }

    pub fn is_primary(&self) -> bool {
        self.role == ActorRole::Primary
    }
}

/// Materialized, committed effect owned by the canonical Timeline domain.
/// Other modules produce this value but Timeline never depends on the generator.
#[derive(Debug, Clone, PartialEq)]
pub enum AppliedEffect {
    ImageDescribed(super::ImageDescriptionTarget, String),
    CharacterStateChanged(CharacterBehavior),
    CharacterWorkingStateReplaced(CharacterWorkingState),
    RelationshipChanged(crate::relationships::RelationshipChange),
    CharacterVariablesChanged(std::collections::BTreeMap<String, Value>),
    CharacterMemoryChanged(MemoryChange),
    /// Sanitized public match fact committed together with the reply.
    GameAdvanced(crate::games::GameFact),
    ReminderChanged(crate::reminder_contract::ReminderChange),
    ReminderToolResult(String),
}

#[cfg(test)]
mod character_behavior_tests {
    use super::*;

    #[test]
    fn proposed_deltas_use_bounded_python_default_scale() {
        let initial = CharacterBehavior::default();
        assert_eq!(initial.attitude, 60.0);
        assert_eq!(initial.boredom, 10.0);
        assert_eq!(initial.stress, 5.0);
        let delta = CharacterStateDelta {
            attitude: 1000.0,
            boredom: -1000.0,
            stress: -1.0,
        };
        let next = initial.apply(delta).unwrap();
        assert_eq!(next.attitude, 66.0);
        assert_eq!(next.boredom, 4.0);
        assert_eq!(next.stress, 4.0);
        let capped = CharacterBehavior {
            attitude: 100.0,
            boredom: 0.0,
            stress: 100.0,
        };
        assert_eq!(capped.apply(delta).unwrap().attitude, 100.0);
        assert_eq!(capped.apply(delta).unwrap().boredom, 0.0);
        assert!(
            initial
                .apply(CharacterStateDelta {
                    attitude: f64::NAN,
                    boredom: 0.0,
                    stress: 0.0,
                })
                .is_none()
        );
    }
}
