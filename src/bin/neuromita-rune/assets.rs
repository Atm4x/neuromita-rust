use super::theme::c;
use rune::{El, Image, ImageCache, SurfaceFit, el};
use std::{collections::HashMap, sync::Arc};

pub struct Assets {
    pub background: Image,
    pub logo: Image,
    icons: HashMap<&'static str, Image>,
}

impl Assets {
    pub fn load() -> Self {
        let cache = ImageCache::new(Arc::new(|| {}));
        let background = cache.load(&include_bytes!("../../../assets/launcher_ui/bg.jpg")[..]);
        let logo = cache.load(&include_bytes!("../../../assets/launcher_ui/NM_Logo.png")[..]);
        let sources: &[(&str, &[u8])] = &[
            (
                "home",
                include_bytes!("../../../assets/icons/fontawesome/house.svg"),
            ),
            (
                "settings",
                include_bytes!("../../../assets/icons/fontawesome/gear.svg"),
            ),
            (
                "sandbox",
                include_bytes!("../../../assets/icons/fontawesome/flask.svg"),
            ),
            (
                "hub",
                include_bytes!("../../../assets/icons/ai-hub/sparkles.svg"),
            ),
            (
                "tts",
                include_bytes!("../../../assets/icons/ai-hub/waveform.svg"),
            ),
            (
                "asr",
                include_bytes!("../../../assets/icons/ai-hub/microphone.svg"),
            ),
            (
                "runtime",
                include_bytes!("../../../assets/icons/ai-hub/microchip.svg"),
            ),
            (
                "rag",
                include_bytes!("../../../assets/icons/ai-hub/cube.svg"),
            ),
            (
                "extension",
                include_bytes!("../../../assets/icons/ai-hub/puzzle.svg"),
            ),
            (
                "refresh",
                include_bytes!("../../../assets/icons/fontawesome/rotate-right.svg"),
            ),
            (
                "releases",
                include_bytes!("../../../assets/icons/fontawesome/rectangle-list.svg"),
            ),
            (
                "gallery",
                include_bytes!("../../../assets/icons/fontawesome/images.svg"),
            ),
            (
                "wiki",
                include_bytes!("../../../assets/icons/fontawesome/book-open.svg"),
            ),
            (
                "logs",
                include_bytes!("../../../assets/icons/fontawesome/list.svg"),
            ),
            (
                "github",
                include_bytes!("../../../assets/icons/fontawesome/github.svg"),
            ),
            (
                "discord",
                include_bytes!("../../../assets/icons/fontawesome/discord.svg"),
            ),
            (
                "youtube",
                include_bytes!("../../../assets/icons/fontawesome/youtube.svg"),
            ),
            (
                "boosty",
                include_bytes!("../../../assets/icons/material/fire.svg"),
            ),
            (
                "globe",
                include_bytes!("../../../assets/icons/fontawesome/globe.svg"),
            ),
            (
                "rust",
                include_bytes!("../../../assets/icons/fontawesome/rust.svg"),
            ),
            (
                "unity",
                include_bytes!("../../../assets/icons/material/unity.svg"),
            ),
            (
                "play",
                include_bytes!("../../../assets/icons/fontawesome/play.svg"),
            ),
            (
                "down",
                include_bytes!("../../../assets/icons/fontawesome/chevron-down.svg"),
            ),
            (
                "external",
                include_bytes!("../../../assets/icons/fontawesome/external-link.svg"),
            ),
            (
                "check",
                include_bytes!("../../../assets/icons/fontawesome/check.svg"),
            ),
        ];
        let icons = sources
            .iter()
            .map(|(key, bytes)| {
                let image = cache.svg(*bytes, 64.0, 1.0);
                image.wait().expect("embedded SVG");
                (*key, image)
            })
            .collect();
        background.wait().expect("embedded Home artwork");
        logo.wait().expect("embedded NeuroMita logo");
        Self {
            background,
            logo,
            icons,
        }
    }
    pub fn icon(&self, key: &str, size: f32, color: &str) -> El {
        el().size(size, size)
            .pixels_fit(self.icons[key].pixels(), SurfaceFit::Fit)
            .pixels_tint(c(color))
    }
    pub fn logo(&self, size: f32) -> El {
        el().size(size, size)
            .pixels_fit(self.logo.pixels(), SurfaceFit::Fit)
    }
}
