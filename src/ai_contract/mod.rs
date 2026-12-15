//! Stable AI model, worker, device and speech contracts; no runtime or storage owners.

pub mod model_identity;
mod resources;
pub mod speech;
pub mod speech_languages;
pub use resources::{NativeFileRef, TensorRtRuntime, VoiceSetReference};
pub(crate) use resources::{
    TensorRtReferenceError, parse_sha256, portable_component, valid_identifier, valid_set_id,
};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiService {
    Tts,
    Asr,
    Embedding,
    Reranker,
    Beats,
    VoiceConversion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeBackend {
    Cpu,
    Cuda,
    Wgpu,
    Onnx,
    Flex,
    Trt,
}

impl NativeBackend {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Cuda => "cuda",
            Self::Wgpu => "wgpu",
            Self::Onnx => "onnx",
            Self::Flex => "flex",
            Self::Trt => "trt",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PciAddress {
    pub domain: u16,
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}

impl std::fmt::Display for PciAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:04x}:{:02x}:{:02x}.{:x}",
            self.domain, self.bus, self.device, self.function
        )
    }
}
