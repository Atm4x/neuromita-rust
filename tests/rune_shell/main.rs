#[cfg(feature = "rune-ui")]
#[allow(dead_code, unused_imports)]
#[path = "../../src/bin/desktop-common"]
mod desktop_common {
    pub mod contracts;
}

#[cfg(feature = "rune-ui")]
mod desktop {
    mod rune_chat_feature;
}

#[allow(dead_code)]
#[path = "../../src/bin/neuromita-rune/features/logs.rs"]
pub mod logs;

mod rune_log_document;
mod rune_resource_features;
mod rune_shell_lifecycle;
