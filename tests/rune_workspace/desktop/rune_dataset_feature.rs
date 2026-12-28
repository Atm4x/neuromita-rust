//! The actual Dataset owner and its read contracts, without a renderer or command transport.
#![cfg(feature = "rune-ui")]
#[allow(dead_code)]
mod desktop {
    include!("../../../src/bin/neuromita-rune/features/dataset.rs");
}
