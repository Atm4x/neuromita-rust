//! UI projection of the Presenter-owned release feed.
use super::{settings_state::Tab, state::{Page, State}};
use neuromita::{presentation::{ReleaseLoadState, ReleasesSnapshot}, releases::ReleaseRecord, settings::SettingsArea};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct ReleaseUi {
    snapshot: Arc<ReleasesSnapshot>,
    expanded: Option<String>,
}

impl ReleaseUi {
    pub fn snapshot(&self) -> &Arc<ReleasesSnapshot> { &self.snapshot }
    pub fn expanded(&self) -> Option<&str> { self.expanded.as_deref() }

    pub fn visible_change(&self, next: &ReleasesSnapshot, page: Page, tab: Tab) -> bool {
        let current = &self.snapshot;
        let limit = match page {
            Page::Home => 3,
            Page::Settings if tab == Tab::Section(SettingsArea::Updates) => 3,
            Page::Releases => usize::MAX,
            _ => return false,
        };
        let records = |snapshot: &ReleasesSnapshot| snapshot.records.len().min(limit);
        if records(current) != records(next) { return true; }
        if current.records.iter().zip(next.records.iter()).take(limit).any(|(a, b)| {
            a.id != b.id || a.title != b.title || a.date != b.date || (page == Page::Releases
                && (a.prerelease != b.prerelease || if self.expanded() == Some(a.id.as_str()) {
                    a.details != b.details
                } else { a.summary != b.summary }))
        }) { return true; }
        let loading = |s: &ReleaseLoadState| matches!(s, ReleaseLoadState::Loading);
        let failed = |s: &ReleaseLoadState| matches!(s, ReleaseLoadState::Failed(_));
        if page == Page::Home {
            return next.records.is_empty() && (loading(&current.state) != loading(&next.state)
                || failed(&current.state) != failed(&next.state));
        }
        let error = |a: &ReleaseLoadState, b: &ReleaseLoadState| match (a, b) {
            (ReleaseLoadState::Failed(a), ReleaseLoadState::Failed(b)) => a != b,
            _ => failed(a) != failed(b),
        };
        loading(&current.state) != loading(&next.state) || error(&current.state, &next.state)
    }

    pub fn observe(&mut self, next: Arc<ReleasesSnapshot>) -> bool {
        if Arc::ptr_eq(&self.snapshot, &next) { return false; }
        if self.expanded.as_ref().is_some_and(|id| !next.records.iter().any(|r| &r.id == id)) {
            self.expanded = None;
        }
        self.snapshot = next;
        true
    }

    fn record(&self, id: &str, limit: usize) -> Option<&ReleaseRecord> {
        self.snapshot.records.iter().take(limit).find(|r| r.id == id)
    }
}

impl State {
    pub(super) fn toggle_release_details(&mut self, epoch: u64, id: &str, tx: &mut rune::Tx) {
        if self.page != Page::Releases || self.navigation_epoch() != epoch || self.onboarding.requires_consent || self.onboarding.requires_guide
            || self.release_ui.record(id, usize::MAX).is_none() {
            tx.live_only();
            return;
        }
        let expanded = &mut self.release_ui.expanded;
        *expanded = (expanded.as_deref() != Some(id)).then(|| id.to_owned());
    }

    pub(super) fn open_release(&mut self, source: Page, epoch: u64, id: &str, tx: &mut rune::Tx) {
        if self.page != source || self.navigation_epoch() != epoch || self.onboarding.requires_consent || self.onboarding.requires_guide {
            tx.live_only(); return;
        }
        let limit = match source {
            Page::Home => 3,
            Page::Releases => usize::MAX,
            Page::Settings if self.settings_ui.tab == Tab::Section(SettingsArea::Updates) => 3,
            _ => { tx.live_only(); return; }
        };
        if let Some(record) = self.release_ui.record(id, limit) { let _ = tx.open_url(&record.url); }
        tx.live_only();
    }
}
