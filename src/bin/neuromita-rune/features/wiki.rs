//! Bundled Wiki article history and stable heading identities.
use std::collections::BTreeMap;
use neuromita::onboarding::wiki;

#[derive(Debug, PartialEq, Eq)]
struct Visit {
    id: &'static str,
    anchor: Option<String>,
}

pub struct WikiUi {
    visits: Vec<Visit>,
    cursor: usize,
    russian: Option<bool>,
    error: Option<String>,
    revision: u64,
}

impl Default for WikiUi {
    fn default() -> Self {
        Self {
            visits: vec![Visit { id: "index.md", anchor: None }],
            cursor: 0,
            russian: None,
            error: None,
            revision: 0,
        }
    }
}

impl WikiUi {
    pub fn current(&self) -> &'static wiki::WikiArticle {
        wiki::article(self.visits[self.cursor].id)
            .expect("only bundled wiki article IDs are recorded")
    }
    pub fn anchor(&self) -> Option<&str> { self.visits[self.cursor].anchor.as_deref() }
    pub fn revision(&self) -> u64 { self.revision }
    pub fn can_back(&self) -> bool { self.cursor > 0 }
    pub fn can_forward(&self) -> bool { self.cursor + 1 < self.visits.len() }
    pub fn russian(&self, interface_russian: bool) -> bool { self.russian.unwrap_or(interface_russian) }
    pub fn error(&self) -> Option<&str> { self.error.as_deref() }
    pub fn set_error(&mut self, error: Option<String>) { self.error = error; }
    fn changed(&mut self) {
        self.revision = self.revision.checked_add(1).expect("Wiki revision exhausted");
        self.error = None;
    }
    pub fn select(&mut self, article: &'static wiki::WikiArticle, anchor: Option<&str>) {
        let visit = Visit { id: article.id, anchor: anchor.map(str::to_owned) };
        if self.visits[self.cursor] != visit {
            self.visits.truncate(self.cursor + 1);
            self.visits.push(visit);
            self.cursor += 1;
            self.changed();
        }
    }
    pub fn back(&mut self) -> bool {
        if !self.can_back() { return false; }
        self.cursor -= 1;
        self.changed();
        true
    }
    pub fn forward(&mut self) -> bool {
        if !self.can_forward() { return false; }
        self.cursor += 1;
        self.changed();
        true
    }
    pub fn set_language(&mut self, russian: bool) -> bool {
        if self.russian == Some(russian) { return false; }
        self.russian = Some(russian);
        self.changed();
        true
    }
}

pub fn block_keys(markdown: &str) -> Vec<(usize, String)> {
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_preserves_same_page_anchors_and_replaces_forward_branch() {
        let mut ui = WikiUi::default();
        let article = wiki::article("getting-started.md").unwrap();
        ui.select(article, None);
        ui.select(article, Some("first"));
        ui.select(article, Some("second"));
        assert_eq!(ui.anchor(), Some("second"));
        assert!(ui.back());
        assert_eq!(ui.anchor(), Some("first"));
        assert!(ui.can_forward());
        assert!(ui.forward());
        assert_eq!(ui.anchor(), Some("second"));
        assert!(ui.back());
        ui.select(article, None);
        assert!(!ui.can_forward());
        assert!(ui.back());
        assert_eq!(ui.anchor(), Some("first"));
        assert!(ui.set_language(false));
        assert!(!ui.russian(true));
        assert_eq!(ui.anchor(), Some("first"));
        assert!(!ui.set_language(false));
    }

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
