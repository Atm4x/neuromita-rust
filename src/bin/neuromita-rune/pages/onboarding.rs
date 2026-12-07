use super::super::strings;
use super::super::{
    components::{button, error_message, language_options, primary},
    state::State,
    theme::*,
};
use neuromita::{
    onboarding,
    settings::GuideLevel,
};
use rune::{El, ScrollSpec, col, row};
pub fn consent(s: &State) -> El {
    let code = if s.locale.as_str() == "ru" {
        "ru"
    } else {
        "en"
    };
    let content = col()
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
    content.child(super::super::settings_kit::operation_feedback("onboarding-operation-feedback",
        error_message(s).map(|error| (error.to_owned(), DANGER))))
}
mod guide_content;

use super::super::{
    components::action,
    settings_state::Tab,
    state::Page,
};
use neuromita::settings::SettingsArea;
use rune::{SurfaceFit, el};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::desktop) enum GuideTarget {
    Api, Voice, Asr, Models, Characters, Images, Hub, Sandbox, Home, Logs,
}
impl GuideTarget {
    const ALL: [Self; 10] = [Self::Api, Self::Voice, Self::Asr, Self::Models, Self::Characters,
        Self::Images, Self::Hub, Self::Sandbox, Self::Home, Self::Logs];
    fn title(self, ru: bool) -> &'static str {
        let (r, e) = match self {
            Self::Api => ("API", "API"), Self::Voice => ("Озвучка", "Voice"),
            Self::Asr => ("ASR", "ASR"), Self::Models => ("Модели", "Models"),
            Self::Characters => ("Персонажи", "Characters"), Self::Images => ("Изображения", "Images"),
            Self::Hub => ("AI Hub", "AI Hub"), Self::Sandbox => ("Песочница", "Sandbox"),
            Self::Home => ("Главная", "Home"), Self::Logs => ("Логи", "Logs"),
        };
        if ru { r } else { e }
    }
    fn icon(self) -> char {
        match self {
            Self::Voice => '\u{f028}', Self::Asr => '\u{f130}', Self::Characters => '\u{f007}',
            Self::Images => '\u{f030}', Self::Hub => '\u{f2db}', Self::Sandbox => '\u{f0c3}',
            Self::Home => '\u{f015}', Self::Logs => '\u{f03a}', _ => '\u{f013}',
        }
    }
    pub(in crate::desktop) fn destination(self) -> (Page, Option<Tab>) {
        let area = match self {
            Self::Api => SettingsArea::Api, Self::Voice => SettingsArea::Voice,
            Self::Asr => SettingsArea::Asr, Self::Models => SettingsArea::Models,
            Self::Characters => SettingsArea::Characters, Self::Images => SettingsArea::Images,
            Self::Hub => return (Page::AiHub, None), Self::Sandbox => return (Page::Sandbox, None),
            Self::Home => return (Page::Home, None), Self::Logs => return (Page::Logs, None),
        };
        (Page::Settings, Some(Tab::Section(area)))
    }
    pub(in crate::desktop) fn available(self, s: &State) -> bool {
        self.destination().1.is_none_or(|tab| tab.visible(s.settings.as_ref().map(|v| &v.values)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::desktop) enum GuideAction {
    Page(usize), Level(GuideLevel), Language(bool), Open(GuideTarget), Close,
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::desktop) struct GuideSnapshot {
    level: GuideLevel,
    index: usize,
    russian: bool,
    pending: bool,
    available: Vec<GuideTarget>,
    error: Option<String>,
}
impl GuideSnapshot {
    pub(in crate::desktop) fn from_state(s: &State, links: bool) -> Self {
        Self {
            level: s.onboarding.guide_level,
            index: s.guide_index(),
            russian: s.guide_code() == "ru",
            pending: s.guide_pending,
            available: if links { GuideTarget::ALL.into_iter().filter(|t| t.available(s)).collect() } else { Vec::new() },
            error: s.error.clone(),
        }
    }
    fn local(&self, ru: &str, en: &str) -> String {
        if self.russian { ru.into() } else { en.into() }
    }
    fn code(&self) -> &'static str { if self.russian { "ru" } else { "en" } }
}

fn page_title(page: &onboarding::guide::GuidePage, code: &str) -> String {
    if page.id == "cameradependencies" {
        if code == "ru" { "Камера — нативный захват".into() } else { "Camera — native capture".into() }
    } else { page.title(code).into() }
}

pub(in crate::desktop) fn guide_view<S: 'static>(
    model: &GuideSnapshot, logo: El, send: fn(&mut S, GuideAction),
) -> El {
    let level = model.level;
    let count = onboarding::guide::count(level);
    let index = model.index.min(count.saturating_sub(1));
    let code = model.code();
    let page = onboarding::guide::page(level, index);
    let available = &model.available;
    let mut contents = col().w_full().gap(5.0);
    let mut current_section = None;
    for (i, item) in onboarding::guide::pages(level).enumerate() {
        let section = item.section();
        if current_section != Some(section) {
            contents = contents.child(eyebrow(section.title(code)));
            current_section = Some(section);
        }
        let title = page_title(item, code);
        let selected = i == index;
        contents = contents.child(
            action(&format!("guide-content-{}", item.id), &title)
                .role("button").w_full().h(48.0).justify_start()
                .fill(c(if selected { ACCENT_SOFT } else { CONTROL }))
                .border(1.0, c(if selected { ACCENT_BORDER } else { BORDER }))
                .disabled(model.pending)
                .child(label(title, 13.0, 600.0, TEXT).grow(1.0).min_w(0.0).wrap())
                .on_press(move |s: &mut S| send(s, GuideAction::Page(i))),
        );
    }
    let mut detail = col().w_full().gap(12.0);
    if let Some(page) = page {
        detail = detail.child(eyebrow(page.section().title(code)))
            .child(label(page_title(page, code), 24.0, 700.0, TEXT).wrap());
        for (i, step) in guide_content::steps(page.id).iter().enumerate() {
            let target = step.target;
            let title = target.title(model.russian);
            let card = panel().w_full().padding(13.0).gap(10.0)
                .child(row().w_full().items_center().gap(12.0)
                    .child(el().size(42.0, 42.0).radius(9.0).fill(c(ACCENT_SOFT)).center()
                        .child(super::super::settings_kit::glyph(target.icon(), 20.0, ICON)))
                    .child(col().grow(1.0).min_w(0.0).gap(5.0)
                        .child(heading(format!("{}. {}", i + 1, title)).wrap())
                        .child(body(if model.russian { step.ru } else { step.en }).wrap())));
            detail = detail.child(if available.contains(&target) {
                card.child(button(&format!("guide-open-{i}"), title.into()).w_full()
                    .disabled(model.pending)
                    .on_press(move |s: &mut S| send(s, GuideAction::Open(target))))
            } else { card });
        }
    }
    let mut content = col().key("guide-page").w_full().h_full().padding(PAGE_PAD).gap(12.0).fill(c(BACKGROUND))
        .child(row().items_center().gap(12.0)
            .child(logo)
            .child(label(model.local("Руководство", "Guide"), 30.0, 750.0, TEXT))
            .child(spacer())
            .child(button("guide-language-ru", "RU".into()).fill(c(if model.russian { ACCENT_SOFT } else { CONTROL }))
                .on_press(move |s: &mut S| send(s, GuideAction::Language(true))))
            .child(button("guide-language-en", "EN".into()).fill(c(if !model.russian { ACCENT_SOFT } else { CONTROL }))
                .on_press(move |s: &mut S| send(s, GuideAction::Language(false))))
            .child(label(format!("{} / {}", index + 1, count), 15.0, 600.0, MUTED))
            .child(button("guide-close", model.local("Завершить", "Finish"))
                .disabled(model.pending).on_press(move |s: &mut S| send(s, GuideAction::Close))))
        .child(row().gap(8.0).children([
            (GuideLevel::Basic, model.local("Быстрый старт", "Quick start")),
            (GuideLevel::Advanced, model.local("Голос и ввод", "Voice & input")),
            (GuideLevel::Full, model.local("Все возможности", "Everything")),
        ].into_iter().map(|(l, title)| button(&format!("guide-level-{}", l.index()), title)
            .fill(c(if l == level { ACCENT_SOFT } else { CONTROL }))
            .disabled(model.pending || l == level)
            .on_press(move |s: &mut S| send(s, GuideAction::Level(l))))))
        .child(row().w_full().grow(1.0).min_h(0.0).gap(12.0)
            .child(panel().w(250.0).min_h(0.0).padding(10.0)
                .child(col().key("guide-contents").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(contents)))
            .child(panel().grow(1.0).min_w(0.0).min_h(0.0).padding(16.0)
                .child(col().key(format!("guide-detail-{index}")).w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(detail))))
        .child(row().items_center().gap(8.0)
            .child(button("guide-prev", model.local("Назад", "Back")).disabled(index == 0 || model.pending)
                .on_press(move |s: &mut S| send(s, GuideAction::Page(index.saturating_sub(1)))))
            .child(spacer())
            .child(primary("guide-next", if index + 1 >= count { model.local("Завершить", "Finish") } else { model.local("Далее", "Next") })
                .disabled(model.pending).on_press(move |s: &mut S| send(s, if index + 1 >= count { GuideAction::Close } else { GuideAction::Page(index + 1) }))));
    if let Some(error) = &model.error {
        content = content.child(body(error).color(c(DANGER)).wrap());
    }
    content
}

pub fn guide(s: &State) -> El {
    guide_view(&GuideSnapshot::from_state(s, false), s.assets.logo(46.0), State::guide_action)
}

pub(in crate::desktop) fn guide_logo(image: Option<&rune::Image>) -> El {
    let logo = el().size(46.0, 46.0);
    if let Some(i) = image { logo.pixels_fit(i.pixels(), SurfaceFit::Fit) } else { logo }
}

#[cfg(test)]
mod tests {
    #[test]
    fn native_instructions_cover_each_registered_page() {
        for page in neuromita::onboarding::guide::PAGES {
            let steps = super::guide_content::steps(page.id);
            assert!(!steps.is_empty(), "{}", page.id);
            assert!(steps.iter().all(|step| !step.ru.is_empty() && !step.en.is_empty()));
        }
    }
}
