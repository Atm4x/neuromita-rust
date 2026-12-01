use rune::{Color, El, TextStyle, col, el, text};

pub const BACKGROUND: &str = "#0A0A18";
pub const SIDEBAR: &str = "#0E101F";
pub const PANEL: &str = "#151625";
pub const PANEL_DARK: &str = "#10111FEF";
pub const CONTROL: &str = "#1C1D2D";
pub const BORDER: &str = "#2D293E";
pub const ACCENT_BORDER: &str = "#783652";
pub const TEXT: &str = "#F3EDF6";
pub const MUTED: &str = "#BCA9BB";
pub const SUBTLE: &str = "#8B839B";
pub const ICON: &str = "#FFD2EC";
pub const ACCENT: &str = "#B74B7D";
pub const ACCENT_HOVER: &str = "#CE6091";
pub const ACCENT_PRESSED: &str = "#9B3C68";
pub const ACCENT_SOFT: &str = "#392137";
pub const ACCENT_END: &str = "#C0476F";
pub const SUCCESS: &str = "#7FE38C";
pub const RUST: &str = "#EE8454";
pub const TRANSPARENT: &str = "#00000000";
pub const SCRIM_BOTTOM: &str = "#0A0A18E8";
pub const SCRIM_TOP: &str = "#0A0A1859";

pub const SIDEBAR_WIDTH: f32 = 222.0;
pub const RADIUS: f32 = 14.0;
pub const PAGE_PAD: f32 = 32.0;

pub fn c(value: &str) -> Color {
    rune_core::color::hex(value).expect("valid theme hex")
}
pub fn label(value: impl Into<String>, size: f32, weight: f32, color: &str) -> El {
    text(value.into())
        .font(TextStyle::new(size, weight))
        .color(c(color))
}
pub fn body(value: impl Into<String>) -> El {
    label(value, 14.0, 400.0, MUTED)
}
pub fn heading(value: impl Into<String>) -> El {
    label(value, 19.0, 650.0, TEXT)
}
pub fn eyebrow(value: impl Into<String>) -> El {
    label(value, 11.0, 700.0, ACCENT_HOVER)
}
pub fn spacer() -> El {
    el().grow(1.0).min_w(0.0).min_h(0.0)
}
pub fn divider() -> El {
    el().w_full().h(1.0).fill(c(BORDER))
}
pub fn panel() -> El {
    col().radius(RADIUS).fill(c(PANEL)).border(1.0, c(BORDER))
}
pub const DANGER: &str = "#EE8796";
pub const HOME_CARD_HEIGHT: f32 = 62.0;
pub const PLAY_HEIGHT: f32 = 70.0;

/// Adapt the shared NeuroMita palette to Rune Kit controls and anchored overlays.
pub fn kit() -> rune_kit::Kit {
    let mut kit = rune_kit::Kit::from_palette_focus(
        rune_kit::PaletteSeed {
            bg: c(BACKGROUND),
            fg: c(TEXT),
            accent: c(ACCENT),
        },
        rune_kit::PaletteFocus::Accent,
    );
    kit.c.bg_base = c(CONTROL);
    kit.c.surface_base = c(CONTROL);
    kit.c.border_base = c(BORDER);
    kit.c.border_focus = c(ACCENT_HOVER);
    kit.c.text_muted = c(MUTED);
    kit.c.text_faint = c(SUBTLE);
    kit.c.icon_muted = c(MUTED);
    kit.radius.md = 9.0;
    kit
}

// SettingsTheme tokens: composited by Rune over the same canvas as the Slint reference.
pub const SETTINGS_PANEL: &str = "#0E101F";
pub const SETTINGS_WORKSPACE: &str = "#0E101FFA";
pub const SETTINGS_BORDER: &str = "#252236E6";
pub const SETTINGS_SECTION: &str = "#090A16B8";
pub const SETTINGS_SECTION_CONTENT: &str = "#0809136B";
pub const SETTINGS_FIELD: &str = "#090A16E0";
pub const SETTINGS_FIELD_BORDER: &str = "#FFFFFF1F";
pub const SETTINGS_HEADING_BG: &str = "#B74B7D1F";
pub const SETTINGS_BUTTON: &str = "#FFFFFF0A";
pub const SETTINGS_BUTTON_BORDER: &str = "#FFFFFF14";
pub const SETTINGS_BUTTON_HOVER: &str = "#B74B7D1F";
pub const SETTINGS_HEADER_HOVER: &str = "#FFFFFF06";
pub const SETTINGS_ICON_BG: &str = "#B74B7D1A";
pub const SETTINGS_ICON_BORDER: &str = "#B74B7D33";
pub const SETTINGS_ARROW: &str = "#FF9ED3";
pub const SETTINGS_SWITCH_OFF: &str = "#FFFFFF1E";
pub const SETTINGS_SWITCH_ON: &str = "#79E78CEB";
pub const SETTINGS_SWITCH_KNOB: &str = "#FFFFFFF0";
pub const SETTINGS_SWITCH_KNOB_BORDER: &str = "#0F11212E";
pub const SETTINGS_SWITCH_DISABLED: &str = "#090A12DC";
pub const SETTINGS_SWITCH_DISABLED_KNOB: &str = "#848692BE";
pub const SETTINGS_WARNING: &str = "#FFB544";
pub const SETTINGS_HERO_ICON: &str = "#FF6DB7";

pub const SETTINGS_VOICE_TAB_SURFACE: &str = "#171827";
pub const SETTINGS_VOICE_TAB_OUTLINE: &str = "#55506560";
pub const SETTINGS_SPIN_VALUE: &str = "#0E101F";
pub const SETTINGS_SPIN_ARROWS: &str = "#090A16";
pub const SETTINGS_ASR_ROW: &str = "#141628EB";
pub const SETTINGS_ASR_ROW_BORDER: &str = "#FFFFFF12";
pub const SETTINGS_ASR_DANGER: &str = "#D64545";

// ProviderDelegate badge palette, taken from the PyQt reference.
pub const PROVIDER_FREE: &str = "#4CAF50";
pub const PROVIDER_LOCAL: &str = "#4FC3F7";
pub const PROVIDER_LOCAL_TEXT: &str = "#0B1220";
pub const PROVIDER_RU: &str = "#2D66C3";
pub const PROVIDER_PAID: &str = "#FFC107";
