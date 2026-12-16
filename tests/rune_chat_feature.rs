//! The actual chat UI owner, projection and editor, without a renderer or runtime.
#![cfg(feature = "rune-ui")]
#![allow(dead_code, unused_imports)]

#[path = "../src/bin/desktop-common"]
mod desktop_common {
    pub mod contracts;
}

#[path = "../src/bin/neuromita-rune/features"]
mod desktop {
    #[path = "chat/mod.rs"]
    mod chat;
}
