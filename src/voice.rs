use std::{future::Future, pin::Pin, sync::Arc};

use thiserror::Error;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Error, PartialEq, Eq)]
#[error("volume must be between 0 and 100")]
pub struct VolumeError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Volume(u8);

impl Volume {
    pub fn new(value: u8) -> Result<Self, VolumeError> {
        if value > 100 {
            return Err(VolumeError);
        }
        Ok(Self(value))
    }
    pub fn get(self) -> u8 {
        self.0
    }
}
impl TryFrom<u8> for Volume {
    type Error = VolumeError;
    fn try_from(value: u8) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}
impl From<Volume> for u8 {
    fn from(value: Volume) -> Self {
        value.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceOptions {
    pub voice: String,
    pub character: Option<crate::identity::CharacterId>,
    pub volume: Volume,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoicePlan {
    Disabled,
    Synthesize(VoiceOptions),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioFormat {
    Wave,
}

#[derive(Debug, Clone)]
pub struct AudioArtifact {
    pub format: AudioFormat,
    pub bytes: Arc<[u8]>,
}

#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum VoiceError {
    #[error("voice engine is not configured")]
    Unavailable,
    #[error("voice generation failed: {0}")]
    Generation(String),
}

pub type VoiceFuture<'a> =
    Pin<Box<dyn Future<Output = Result<AudioArtifact, VoiceError>> + Send + 'a>>;
pub trait VoiceProvider: Send + Sync {
    fn synthesize(&self, text: Arc<str>, options: VoiceOptions) -> VoiceFuture<'_>;
}

pub struct UnavailableVoiceProvider;
impl VoiceProvider for UnavailableVoiceProvider {
    fn synthesize(&self, _text: Arc<str>, _options: VoiceOptions) -> VoiceFuture<'_> {
        Box::pin(async { Err(VoiceError::Unavailable) })
    }
}
