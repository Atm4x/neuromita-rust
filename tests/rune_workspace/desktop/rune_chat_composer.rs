//! Test the production composer with Rune's actual editor, without a renderer.
#![cfg(feature = "rune-ui")]
#![allow(dead_code)]
#[path = "../../../src/bin/neuromita-rune/features/chat"]
mod desktop {
    #[path = "composer.rs"]
    mod composer;
}
