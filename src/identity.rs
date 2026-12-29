use std::fmt;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CharacterId {
    Crazy,
    Kind,
    Cappie,
    ShortHair,
    Mila,
    Sleepy,
    Ghost,
    Creepy,
    GameMaster,
    Gyaru,
}

impl CharacterId {
    pub const ALL: [Self; 10] = [
        Self::Crazy,
        Self::Kind,
        Self::Cappie,
        Self::ShortHair,
        Self::Mila,
        Self::Sleepy,
        Self::Ghost,
        Self::Creepy,
        Self::GameMaster,
        Self::Gyaru,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Crazy => "Crazy",
            Self::Kind => "Kind",
            Self::Cappie => "Cappie",
            Self::ShortHair => "ShortHair",
            Self::Mila => "Mila",
            Self::Sleepy => "Sleepy",
            Self::Ghost => "Ghost",
            Self::Creepy => "Creepy",
            Self::GameMaster => "GameMaster",
            Self::Gyaru => "Gyaru",
        }
    }

    /// Only these actors have a controllable avatar in the supplied F player.
    pub const fn in_native_scene(self) -> bool {
        matches!(
            self,
            Self::Crazy
                | Self::Kind
                | Self::Cappie
                | Self::ShortHair
                | Self::Mila
                | Self::Sleepy
                | Self::Ghost
                | Self::Creepy
                | Self::Gyaru
        )
    }
    /// The player's BatchB extension registers the numeric CharacterType 11.
    /// ToString(), camera headers and permit filenames all use the wire value.
    pub(crate) const fn wire(self) -> &'static str {
        match self {
            Self::Gyaru => "11",
            _ => self.as_str(),
        }
    }
    /// The legacy wire name "Mita" belongs to Crazy. It is not a storage alias.
    pub(crate) fn native(name: &str) -> Option<Self> {
        match name {
            "Mita" => Some(Self::Crazy),
            "11" => Some(Self::Gyaru),
            _ => Self::parse(name).filter(|id| id.in_native_scene()),
        }
    }

    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|id| *id == self)
            .expect("the built-in catalog is exhaustive")
    }

    pub fn from_index(index: i32) -> Option<Self> {
        usize::try_from(index)
            .ok()
            .and_then(|index| Self::ALL.get(index).copied())
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|id| id.as_str() == value)
    }
}

impl fmt::Display for CharacterId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RequestId(pub Uuid);

impl RequestId {
    pub(crate) fn new() -> Self {
        Self(Uuid::new_v4())
    }
}
impl fmt::Display for RequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct EventId(pub Uuid);

impl EventId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}
impl Default for EventId {
    fn default() -> Self {
        Self::new()
    }
}
