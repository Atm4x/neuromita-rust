use super::strings;
pub mod about;
mod api;
mod api_pipeline;
mod asr;
mod characters;
mod engine;
pub mod home;
pub mod gallery;
pub mod logs;
pub mod hub;
pub mod onboarding;
pub mod releases;
pub mod sandbox;
pub mod settings;
mod standard;
use super::{
    state::{Page, State},
    theme::*,
};
use rune::{El, col, el};
pub fn placeholder(s: &State, page: Page) -> El {
    col()
        .key(format!("page-{}", page.key()))
        .w_full()
        .h_full()
        .padding(PAGE_PAD)
        .gap(16.0)
        .fill(c(BACKGROUND))
        .child(label(s.t(page.title()), 32.0, 700.0, TEXT))
        .child(
            panel()
                .grow(1.0)
                .center()
                .gap(14.0)
                .child(
                    el().size(64.0, 64.0)
                        .radius(18.0)
                        .center()
                        .fill(c(ACCENT_SOFT))
                        .child(s.assets.icon(page.icon(), 30.0, ICON)),
                )
                .child(heading(s.t(strings::page_pending())))
                .child(body(s.t(strings::page_pending_detail())).wrap()),
        )
}

mod voice_forms;
