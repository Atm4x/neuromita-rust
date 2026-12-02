//! Recognized text returned by the official native speech service.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transcript {
    pub text: String,
    pub language: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct AsrCapabilities {
    pub streaming: Option<AsrStreamingCapability>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct AsrStreamingCapability {
    pub sample_rate_hz: u32,
    pub max_packet_samples: usize,
    pub max_utterance_samples: usize,
}

#[derive(Debug)]
pub enum AsrStreamInput {
    Samples(Vec<i16>),
    Finish,
    Cancel,
}
