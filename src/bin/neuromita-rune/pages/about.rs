use super::super::strings;
use super::super::{
    components::{action, header},
    state::{Page, State},
    theme::*,
};
use rune::{El, ScrollSpec, col, el, row};
fn link(s: &State, key: &str, title: String, url: &'static str) -> El {
    action(key, &title)
        .h(47.0)
        .grow(1.0)
        .min_w(0.0)
        .justify_start()
        .child(s.assets.icon("github", 18.0, ICON))
        .child(label(title, 13.0, 650.0, TEXT).truncate())
        .child(spacer())
        .child(s.assets.icon("external", 12.0, SUBTLE))
        .on_press_tx(move |_: &mut State, tx| {
            let _ = tx.open_url(url);
        })
}
pub fn view(s: &State) -> El {
    col()
        .key("page-about")
        .w_full()
        .h_full()
        .fill(c(BACKGROUND))
        .padding(PAGE_PAD)
        .gap(20.0)
        .child(header(s, Page::About, s.t(strings::about_subtitle())))
        .child(
            col()
                .key("about-scroll")
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(
                    col()
                        .w_full()
                        .gap(16.0)
                        .child(
                            row()
                                .key("about-hero")
                                .w_full()
                                .min_h(166.0)
                                .padding(23.0)
                                .gap(22.0)
                                .items_center()
                                .radius(18.0)
                                .gradient(c(PANEL), c(ACCENT_SOFT))
                                .border(1.0, c(ACCENT_BORDER))
                                .child(s.assets.logo(108.0))
                                .child(
                                    col()
                                        .grow(1.0)
                                        .gap(9.0)
                                        .child(eyebrow("DESKTOP CLIENT"))
                                        .child(label("NeuroMita", 30.0, 750.0, TEXT))
                                        .child(body(s.t(strings::about_client())))
                                        .child(label(
                                            format!("v{} · Rune", neuromita::version::VERSION),
                                            13.0,
                                            650.0,
                                            TEXT,
                                        )),
                                ),
                        )
                        .child(
                            panel()
                                .key("about-project")
                                .w_full()
                                .padding(22.0)
                                .gap(11.0)
                                .child(heading(s.t(strings::about_project())))
                                .child(body(s.t(strings::about_description())).w_full().wrap())
                                .child(divider())
                                .child(body(s.t(strings::about_migration())).w_full().wrap()),
                        )
                        .child(
                            panel()
                                .key("about-stack")
                                .w_full()
                                .padding(22.0)
                                .gap(12.0)
                                .child(heading(s.t(strings::about_stack())))
                                .child(
                                    row().gap(10.0).children(
                                        ["Rust", "Rune · 45e23755", "Native UI"].into_iter().map(
                                            |t| {
                                                row()
                                                    .h(31.0)
                                                    .radius(8.0)
                                                    .px(10.0)
                                                    .center()
                                                    .fill(c(CONTROL))
                                                    .border(1.0, c(BORDER))
                                                    .child(label(t, 12.0, 600.0, MUTED))
                                            },
                                        ),
                                    ),
                                ),
                        )
                        .child(
                            panel()
                                .key("about-links")
                                .w_full()
                                .padding(22.0)
                                .gap(13.0)
                                .child(heading(s.t(strings::about_links())))
                                .child(
                                    row()
                                        .gap(12.0)
                                        .child(link(
                                            s,
                                            "source-main",
                                            s.t(strings::about_main_source()),
                                            "https://github.com/Atm4x/NeuroMita",
                                        ))
                                        .child(link(
                                            s,
                                            "source-rust",
                                            s.t(strings::about_rust_source()),
                                            "https://github.com/Atm4x/neuromita-rust",
                                        )),
                                ),
                        )
                        .child(el().h(4.0)),
                ),
        )
        .child(
            row()
                .key("about-footer")
                .items_center()
                .gap(8.0)
                .child(s.assets.icon("rust", 15.0, RUST))
                .child(label(
                    format!("NeuroMita · v{}", neuromita::version::VERSION),
                    12.0,
                    500.0,
                    SUBTLE,
                ))
                .child(spacer())
                .child(label("Rune / MIT", 12.0, 500.0, SUBTLE)),
        )
}
