#[allow(dead_code)]
#[path = "../../src/bin/neuromita-rune/features/chat/disclosure.rs"]
mod disclosure;

#[cfg(feature = "rune-ui")]
#[allow(dead_code, unused_imports)]
#[path = "../../src/bin/desktop-common"]
mod desktop_common {
    pub mod contracts;
}

mod rune_chat_disclosure;
mod rune_message_sessions;

// The production owners use pub(in crate::desktop) for their UI boundary.
mod desktop {
    mod rune_chat_operations;
}
