use super::super::strings;
use super::super::{
    components::{button, error_panel, language_options, primary},
    state::State,
    theme::*,
};
use neuromita::{
    onboarding::{self, GuideChange},
    settings::GuideLevel,
};
use rune::{El, ScrollSpec, col, row};
pub fn consent(s: &State) -> El {
    let code = if s.locale.as_str() == "ru" {
        "ru"
    } else {
        "en"
    };
    let mut content = col()
        .w_full()
        .h_full()
        .padding(PAGE_PAD)
        .gap(15.0)
        .fill(c(BACKGROUND))
        .child(
            row()
                .items_center()
                .gap(16.0)
                .child(s.assets.logo(60.0))
                .child(label(s.t(strings::onboarding_eula()), 30.0, 750.0, TEXT).wrap()),
        )
        .child(
            row()
                .gap(20.0)
                .grow(1.0)
                .min_h(0.0)
                .child(
                    panel().grow(1.0).min_w(0.0).padding(18.0).child(
                        col()
                            .grow(1.0)
                            .min_h(0.0)
                            .scroll(ScrollSpec::default())
                            .child(body(onboarding::eula_text(code)).wrap()),
                    ),
                )
                .child(
                    panel()
                        .w(250.0)
                        .padding(16.0)
                        .gap(10.0)
                        .child(heading(s.t(strings::settings_language())))
                        .child(language_options(s)),
                ),
        )
        .child(
            row()
                .items_center()
                .gap(12.0)
                .child(body(s.t(strings::onboarding_required())).grow(1.0).wrap())
                .child(
                    primary("accept-eula", s.t(strings::onboarding_accept()))
                        .on_press(|s: &mut State| s.accept_consent()),
                ),
        );
    if let Some(e) = error_panel(s) {
        content = content.child(e);
    }
    content
}
pub fn guide(s: &State) -> El {
    let level = s.onboarding.guide_level;
    let index = usize::from(s.onboarding.guide_page);
    let count = onboarding::guide::count(level);
    let page = onboarding::guide::page(level, index);
    let code = s.locale.as_str();
    let mut content = col()
        .key("guide-page")
        .w_full()
        .h_full()
        .padding(PAGE_PAD)
        .gap(15.0)
        .fill(c(BACKGROUND))
        .child(
            row()
                .items_center()
                .gap(12.0)
                .child(s.assets.logo(46.0))
                .child(label(s.t(strings::guide_title()), 30.0, 750.0, TEXT))
                .child(spacer())
                .child(
                    button("guide-close", s.t(strings::guide_close()))
                        .disabled(s.guide_pending)
                        .on_press(|s: &mut State| s.guide_change(GuideChange::Complete)),
                )
                .child(label(
                    format!("{} / {}", index + 1, count),
                    15.0,
                    600.0,
                    MUTED,
                )),
        )
        .child(
            row().gap(8.0).children(
                [
                    (GuideLevel::Basic, s.t(strings::guide_basic())),
                    (GuideLevel::Advanced, s.t(strings::guide_advanced())),
                    (GuideLevel::Full, s.t(strings::guide_full())),
                ]
                .into_iter()
                .map(|(l, title)| {
                    button(&format!("guide-level-{}", l.index()), title)
                        .fill(c(if l == level { ACCENT_SOFT } else { CONTROL }))
                        .disabled(s.guide_pending)
                        .on_press(move |s: &mut State| s.guide_change(GuideChange::Level(l)))
                }),
            ),
        )
        .child(
            panel().grow(1.0).min_h(0.0).padding(22.0).child(
                col()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec::default())
                    .child(
                        col()
                            .gap(14.0)
                            .child(heading(page.map(|p| p.title(code)).unwrap_or("")))
                            .child(body(page.map(|p| p.description(code)).unwrap_or("")).wrap()),
                    ),
            ),
        )
        .child(
            row()
                .gap(8.0)
                .items_center()
                .child(
                    button("guide-prev", s.t(strings::guide_prev()))
                        .disabled(index == 0 || s.guide_pending)
                        .on_press(move |s: &mut State| {
                            s.guide_change(GuideChange::Page(index.saturating_sub(1) as u8))
                        }),
                )
                .child(spacer())
                .child(
                    primary(
                        "guide-next",
                        if index + 1 >= count {
                            s.t(strings::guide_finish())
                        } else {
                            s.t(strings::guide_next())
                        },
                    )
                    .disabled(s.guide_pending)
                    .on_press(move |s: &mut State| {
                        s.guide_change(if index + 1 >= count {
                            GuideChange::Complete
                        } else {
                            GuideChange::Page((index + 1) as u8)
                        })
                    }),
                ),
        );
    if let Some(e) = error_panel(s) {
        content = content.child(e);
    }
    content
}
