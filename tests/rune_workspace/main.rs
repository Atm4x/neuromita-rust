//! Full Rune editors, character data and tests that start the application.
#[cfg(feature = "rune-ui")]
#[allow(dead_code, unused_imports)]
#[path = "../../src/bin/desktop-common"]
mod desktop_common {
    pub mod contracts;
}

mod rune_character_data_features;
mod rune_character_profile;
mod rune_engine_speech_features;
mod rune_memory_feature;
#[cfg(feature = "rune-ui")]
#[allow(dead_code)]
#[path = "../../src/bin/neuromita-rune/features/session.rs"]
mod session;

mod rune_model_browser;

// The production owners use pub(in crate::desktop) for their UI boundary.
mod desktop {
    #[cfg(feature = "rune-ui")]
    pub(crate) use super::rune_model_browser::model_catalog;
    mod rune_chat_composer;
    mod rune_dataset_feature;
    mod rune_group_projection;
}

#[cfg(feature = "rune-ui")]
#[path = "../support/core_runtime.rs"]
mod core_runtime;
