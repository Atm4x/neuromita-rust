use std::collections::BTreeMap;

use neuromita::{
    onboarding::wiki::{self, WikiLink, WikiSettingsSection},
    settings::SettingsArea,
};
use rune::{El, ScrollSpec, Tx, col, row};
use rune_kit::Markdown;

use super::super::{
    components::button,
    settings_state::Tab,
    state::{Page, State},
    theme::*,
};

#[derive(Default)]
pub(in crate::desktop) struct WikiUi {
    trail: Vec<&'static str>,
    error: Option<String>,
}

impl WikiUi {
    fn current(&self) -> &'static wiki::WikiArticle {
        wiki::article(self.trail.last().copied().unwrap_or("index.md"))
            .expect("only bundled wiki article IDs are recorded")
    }
}

fn local(s: &State, ru: &str, en: &str) -> String {
    if s.locale.as_str() == "ru" {
        ru.into()
    } else {
        en.into()
    }
}

fn block_keys(markdown: &str) -> Vec<(usize, String)> {
    let mut keys = Vec::new();
    let mut duplicates = BTreeMap::<String, usize>::new();
    let mut fence = None;
    let mut offset = 0;
    for line in markdown.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        if let Some(ch) = line
            .trim_start()
            .chars()
            .next()
            .filter(|c| matches!(c, '\u{60}' | '~'))
        {
            if line.trim_start().chars().take_while(|c| *c == ch).count() >= 3 {
                if fence == Some(ch) {
                    fence = None;
                } else if fence.is_none() {
                    fence = Some(ch);
                }
                continue;
            }
        }
        let count = line.bytes().take_while(|c| *c == b'#').count();
        if fence.is_some() || !(1..=6).contains(&count) {
            continue;
        }
        let Some(title) = line[count..].strip_prefix(' ') else {
            continue;
        };
        let mut slug = String::new();
        for ch in title.trim().chars().flat_map(char::to_lowercase) {
            if ch.is_alphanumeric() {
                slug.push(ch);
            } else if (ch.is_whitespace() || ch == '-') && !slug.is_empty() && !slug.ends_with('-')
            {
                slug.push('-');
            }
        }
        let base = slug.trim_end_matches('-').to_owned();
        if base.is_empty() {
            continue;
        }
        let count = duplicates.entry(base.clone()).or_default();
        let anchor = if *count == 0 {
            base
        } else {
            format!("{base}-{count}")
        };
        *count += 1;
        keys.push((start, format!("wiki-anchor-{anchor}")));
    }
    keys
}

fn show_article(
    s: &mut State,
    tx: &mut Tx,
    article: &'static wiki::WikiArticle,
    anchor: Option<&str>,
) {
    let target = if let Some(anchor) = anchor {
        let target = format!("wiki-anchor-{anchor}");
        if !block_keys(article.markdown(s.locale.as_str()))
            .iter()
            .any(|(_, k)| *k == target)
        {
            s.wiki_ui.error = Some(local(
                s,
                "Раздел в этой статье не найден.",
                "Section not found in this article.",
            ));
            return;
        }
        target
    } else {
        "wiki-article-top".into()
    };
    if s.wiki_ui.current().id != article.id {
        s.wiki_ui.trail.push(article.id);
    }
    tx.scroll_into_view_in("wiki-scroll", target);
}

fn settings(s: &mut State, tx: &mut Tx, section: WikiSettingsSection) {
    use WikiSettingsSection::*;
    let tab = Tab::Section(match section {
        Api => SettingsArea::Api,
        Characters => SettingsArea::Characters,
        Voice => SettingsArea::Voice,
        Language => SettingsArea::Language,
        Microphone => SettingsArea::Asr,
        Models | ModelsRag => SettingsArea::Models,
        Screen => SettingsArea::Images,
    });
    if !tab.visible(s.settings.as_ref().map(|settings| &settings.values)) {
        s.wiki_ui.error = Some(local(
            s,
            "Раздел скрыт. Включите его в общих настройках.",
            "This section is hidden. Enable it in General settings.",
        ));
        return;
    }
    s.navigate(Page::Settings);
    s.select_settings_tab(tab);
    if section == ModelsRag {
        s.settings_ui.expanded.insert("models-rag", true);
        tx.scroll_into_view_in("settings-scroll-models", "settings-section-models-rag");
    }
}

pub(in crate::desktop) fn open(s: &mut State, target: &str, tx: &mut Tx) {
    s.wiki_ui.error = None;
    match wiki::resolve_link(target) {
        Ok(WikiLink::Article { id, anchor }) => {
            show_article(s, tx, wiki::article(id).expect("resolved article"), anchor)
        }
        Ok(WikiLink::SamePageAnchor(anchor)) => {
            show_article(s, tx, s.wiki_ui.current(), Some(anchor))
        }
        Ok(WikiLink::AppHome) => s.navigate(Page::Home),
        Ok(WikiLink::AppSandbox) => s.navigate(Page::Sandbox),
        Ok(WikiLink::AppLogs) => s.navigate(Page::Logs),
        Ok(WikiLink::AppSettings) => s.navigate(Page::Settings),
        Ok(WikiLink::AppSettingsSection(section)) => settings(s, tx, section),
        Ok(WikiLink::External(address)) => {
            if let Err(error) = tx.open_url(address) {
                s.wiki_ui.error = Some(error.to_string());
            }
        }
        Err(_) => {
            s.wiki_ui.error = Some(local(
                s,
                "Эта ссылка недоступна во встроенной Вики.",
                "This link is not available in the bundled Wiki.",
            ));
        }
    }
}

pub(in crate::desktop) fn view(s: &State) -> El {
    let code = s.locale.as_str();
    let current = s.wiki_ui.current();
    let markdown = current.markdown(code);
    let picker = col()
        .w(225.0)
        .gap(8.0)
        .children(wiki::ARTICLES.iter().map(|article| {
            let target = article.id;
            let item = button(
                &format!("wiki-nav-{target}"),
                article.title(code).into(),
                std::convert::identity,
            )
            .on_press(move |s: &mut State, tx: &mut rune::Tx| open(s, target, tx))
            .build();
            if target == current.id {
                item.current(rune::Current::Page)
            } else {
                item
            }
        }));
    let mut article = col()
        .min_w(0.0)
        .w_full()
        .gap(10.0)
        .child(col().key("wiki-article-top").h(1.0));
    if current.id == "index.md" {
        article = article.child(col().equal_columns(2).gap(8.0).children(
            wiki::HOME_CARDS.iter().enumerate().map(|(i, card)| {
                let target = card.destination;
                button(
                    &format!("wiki-card-{i}"),
                    card.title(code).into(),
                    std::convert::identity,
                )
                .description(card.body(code))
                .on_press(move |s: &mut State, tx: &mut rune::Tx| open(s, target, tx))
                .build()
            }),
        ));
    }
    article = article.child(
        Markdown::new(markdown)
            .block_keys(block_keys(markdown))
            .on_link_tx(open)
            .link_menu(false)
            .selectable(true)
            .build(&kit())
            .key(format!("wiki-document-{}", current.id)),
    );
    col()
        .key("page-wiki")
        .w_full()
        .h_full()
        .padding(PAGE_PAD)
        .gap(14.0)
        .fill(c(BACKGROUND))
        .child(
            row()
                .items_center()
                .gap(10.0)
                .child(heading(s.t(Page::Wiki.title())).grow(1.0))
                .child(
                    button(
                        "wiki-back",
                        local(s, "Назад", "Back"),
                        std::convert::identity,
                    )
                    .disabled(s.wiki_ui.trail.is_empty())
                    .on_press(|s: &mut State, tx: &mut rune::Tx| {
                        s.wiki_ui.trail.pop();
                        s.wiki_ui.error = None;
                        tx.scroll_into_view_in("wiki-scroll", "wiki-article-top");
                    })
                    .build(),
                ),
        )
        .children(s.wiki_ui.error.as_ref().map(|error| {
            label(error, 13.0, 450.0, DANGER)
                .key("wiki-link-error")
                .wrap()
        }))
        .child(
            row().grow(1.0).min_h(0.0).gap(14.0).child(picker).child(
                panel()
                    .key("wiki-scroll")
                    .grow(1.0)
                    .min_h(0.0)
                    .min_w(0.0)
                    .padding(20.0)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                        ..Default::default()
                    })
                    .child(article),
            ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn headings_have_stable_unicode_anchors_and_ignore_code() {
        let markdown =
            "# Быстрый старт!\n\n## Test title\n~~~\n## not a heading\n~~~\n## Test title\n";
        let keys = block_keys(markdown);
        assert_eq!(
            keys.iter().map(|(_, key)| key.as_str()).collect::<Vec<_>>(),
            [
                "wiki-anchor-быстрый-старт",
                "wiki-anchor-test-title",
                "wiki-anchor-test-title-1"
            ]
        );
        assert_eq!(keys[0].0, 0);
    }
}
