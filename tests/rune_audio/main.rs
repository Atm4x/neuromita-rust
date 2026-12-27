#[allow(dead_code, unused_imports)]
#[path = "../../src/bin/desktop-common"]
mod desktop_common {
    pub mod contracts;
}

mod rune_beat_cache_feature;
#[cfg(feature = "rune-ui")]
mod rune_cloud_voice_feature;
mod rune_local_voice_feature;

// The production owners use pub(in crate::desktop) for their UI boundary.
mod desktop {
    mod rune_capture_feature;
}
