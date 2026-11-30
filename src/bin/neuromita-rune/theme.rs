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
