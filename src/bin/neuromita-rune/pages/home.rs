use super::super::strings;
use super::super::{
    components::{action, button},
    state::{Page, State},
    theme::*,
};
use neuromita::{launcher::LauncherCommand, presentation::ReleaseLoadState};
use rune::{El, Spring, SurfaceFit, col, el, row};

fn status(
    s: &State,
    key: &str,
    name: &str,
    version: &str,
    installed: bool,
    icon_color: &str,
) -> El {
    row()
        .key(format!("status-{key}"))
        .grow(1.0)
        .min_w(0.0)
        .h(HOME_CARD_HEIGHT)
        .radius(RADIUS)
        .fill(c(PANEL_DARK))
        .border(1.0, c(ACCENT_BORDER))
        .items_center()
        .gap(10.0)
        .padding(10.0)
        .child(
            el().size(38.0, 38.0)
                .radius(10.0)
                .fill(c(CONTROL))
                .center()
                .child(s.assets.icon(key, 25.0, icon_color)),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(label(name, 10.0, 700.0, ACCENT_HOVER))
                .child(label(version, 14.0, 650.0, TEXT).truncate())
                .child(
                    row()
                        .gap(5.0)
                        .items_center()
                        .child(el().size(5.0, 5.0).radius(3.0).fill(c(if installed {
                            SUCCESS
                        } else {
                            SUBTLE
                        })))
                        .child(label(
                            if installed {
                                s.t(strings::launcher_install_installed())
                            } else {
                                s.t(strings::home_not_installed())
                            },
                            10.0,
                            500.0,
                            MUTED,
                        )),
                ),
        )
}
fn releases(s: &State) -> El {
    let mut contents = col().gap(8.0).w_full();
    for (i, rec) in s.releases.records.iter().take(3).enumerate() {
        let url = rec.url.clone();
        contents = contents.child(
            row()
                .key(format!("release-{i}"))
                .h(24.0)
                .items_center()
                .gap(8.0)
                .role("button")
                .label(&rec.title)
                .focusable(true)
                .child(label(&rec.title, 12.0, 600.0, TEXT).grow(1.0).truncate())
                .child(label(&rec.date, 11.0, 450.0, SUBTLE))
                .on_press(move |_: &mut State, tx: &mut rune::Tx| {
                    let _ = tx.open_url(&url);
                }),
        );
    }
    if s.releases.records.is_empty() {
        let message = match &s.releases.state {
            ReleaseLoadState::Loading => s.t(strings::releases_loading()),
            ReleaseLoadState::Failed(_) => s.t(strings::releases_failed()),
            _ => s.t(strings::releases_empty()),
        };
        contents = contents.child(body(message).wrap());
    }
    col()
        .key("releases-card")
        .w(298.0)
        .min_h(PLAY_HEIGHT + HOME_CARD_HEIGHT + 10.0)
        .padding(15.0)
        .gap(10.0)
        .radius(RADIUS)
        .fill(c(PANEL_DARK))
        .border(1.0, c(ACCENT_BORDER))
        .child(
            row()
                .items_center()
                .gap(6.0)
                .child(eyebrow(s.t(strings::home_releases())))
                .child(spacer())
                .child(
                    action("open-releases", &s.t(strings::home_all_releases()))
                        .h(26.0)
                        .px(7.0)
                        .child(label(s.t(strings::home_all()), 12.0, 650.0, ACCENT_HOVER))
                        .child(s.assets.icon("external", 10.0, ACCENT_HOVER))
                        .on_press(|s: &mut State| s.navigate(Page::Releases)),
                ),
        )
        .child(divider())
        .child(contents)
}
fn launcher(s: &State) -> El {
    let caption = if s.running() {
        s.t(strings::home_stop())
    } else {
        s.t(strings::home_play())
    };
    let more = s.t(strings::home_more());
    let unity = s
        .launcher
        .as_ref()
        .and_then(|l| l.installed_version.as_deref())
        .unwrap_or("—");
    let mut result = col()
        .key("launcher-controls")
        .grow(1.0)
        .min_w(0.0)
        .gap(10.0);
    if s.menu {
        result = result.child(
            col()
                .key("play-menu")
                .radius(12.0)
                .padding(8.0)
                .gap(5.0)
                .fill(c(PANEL_DARK))
                .border(1.0, c(BORDER))
                .child(
                    button(
                        "menu-open-folder",
                        s.t(strings::launcher_actions_open_folder()),
                    )
                    .disabled(s.launcher.is_none() && !s.preview)
                    .on_press(|s: &mut State| s.launcher_command(LauncherCommand::OpenLocation)),
                )
                .child(
                    button("menu-settings", s.t(strings::home_launch_settings()))
                        .on_press(|s: &mut State| s.navigate(Page::Settings)),
                )
                .child(
                    button("menu-releases", s.t(Page::Releases.title()))
                        .on_press(|s: &mut State| s.navigate(Page::Releases)),
                ),
        );
    }
    result
        .child(
            row()
                .gap(12.0)
                .w_full()
                .child(status(
                    s,
                    "rust",
                    &s.t(strings::home_app_status()),
                    &format!("v{}", neuromita::version::VERSION),
                    true,
                    RUST,
                ))
                .child(status(
                    s,
                    "unity",
                    &s.t(strings::home_game_status()),
                    unity,
                    s.launcher.as_ref().is_some_and(|l| l.installed),
                    TEXT,
                )),
        )
        // A single clipped outer surface, two independent hit targets and a one-point divider.
        .child(
            row()
                .key("play-controls")
                .w_full()
                .h(PLAY_HEIGHT)
                .radius(RADIUS)
                .clip_rounded(RADIUS)
                .gradient(c(ACCENT), c(ACCENT_END))
                .child(
                    row()
                        .key("play")
                        .grow(1.0)
                        .min_w(0.0)
                        .h_full()
                        .center()
                        .gap(9.0)
                        .role("button")
                        .label(&caption)
                        .focusable(true)
                        .focus_ring(2.0, 2.0, c(ICON))
                        .fill(c(TRANSPARENT))
                        .hover_fill(c(ACCENT_HOVER))
                        .press_fill(c(ACCENT_PRESSED))
                        .motion(Spring::new(0.26, 0.12))
                        .disabled(!s.play_enabled())
                        .child(s.assets.icon(
                            if s.running() { "check" } else { "play" },
                            15.0,
                            TEXT,
                        ))
                        .child(label(caption, 21.0, 750.0, TEXT))
                        .on_press(|s: &mut State| s.launcher_command(LauncherCommand::Toggle)),
                )
                .child(el().w(1.0).h_full().fill(c(ACCENT_BORDER)))
                .child(
                    row()
                        .key("play-more")
                        .w(66.0)
                        .h_full()
                        .center()
                        .role("button")
                        .label(&more)
                        .focusable(true)
                        .focus_ring(2.0, 2.0, c(ICON))
                        .fill(c(TRANSPARENT))
                        .hover_fill(c(ACCENT_HOVER))
                        .press_fill(c(ACCENT_PRESSED))
                        .child(s.assets.icon("down", 16.0, ICON))
                        .on_press(|s: &mut State| s.menu = !s.menu),
                ),
        )
}
pub fn view(s: &State) -> El {
    let message = s
        .notice
        .as_ref()
        .map(|n| s.t(n.clone()))
        .or_else(|| s.launcher.as_ref().and_then(|l| l.error.clone()))
        .unwrap_or_else(|| {
            if s.preview {
                s.t(strings::preview_no_action())
            } else if s.launcher.as_ref().is_some_and(|l| l.external_running) {
                s.t(strings::home_external())
            } else if s.launcher.as_ref().is_some_and(|l| l.busy) {
                s.t(strings::home_busy())
            } else {
                s.t(strings::home_launcher_hint())
            }
        });
    col()
        .key("page-home")
        .w_full()
        .h_full()
        .fill(c(BACKGROUND))
        .clip_rounded(0.0)
        .child(
            el().key("hero-art")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .pixels_fit(s.assets.background.pixels(), SurfaceFit::Fill),
        )
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .linear_gradient(
                    std::f32::consts::PI,
                    &[
                        (0.0, c(SCRIM_TOP)),
                        (0.26, c(TRANSPARENT)),
                        (0.55, c(TRANSPARENT)),
                        (1.0, c(SCRIM_BOTTOM)),
                    ],
                ),
        )
        .child(
            col()
                .key("home-content")
                .grow(1.0)
                .min_h(0.0)
                .padding(PAGE_PAD)
                .gap(12.0)
                .child(
                    row()
                        .key("home-badge")
                        .self_start()
                        .items_center()
                        .gap(7.0)
                        .radius(20.0)
                        .fill(c(PANEL_DARK))
                        .border(1.0, c(ACCENT_BORDER))
                        .px(12.0)
                        .h(27.0)
                        .child(el().size(6.0, 6.0).radius(3.0).fill(c(SUCCESS)))
                        .child(label(s.t(strings::home_badge()), 10.0, 700.0, ICON)),
                )
                .child(label(s.t(strings::home_welcome()), 38.0, 750.0, TEXT).wrap())
                .child(label(s.t(strings::home_subtitle()), 16.0, 450.0, MUTED).wrap())
                .child(spacer())
                .child(
                    row()
                        .key("home-bottom")
                        .items_end()
                        .gap(16.0)
                        .w_full()
                        .child(launcher(s))
                        .child(releases(s)),
                )
                .child(label(message, 11.0, 450.0, MUTED).wrap()),
        )
}
