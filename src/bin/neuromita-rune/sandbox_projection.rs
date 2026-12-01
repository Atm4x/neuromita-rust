//! Selection-scoped UI projections. Timeline and speech draft contents remain owned by Core.
use neuromita::{presentation::SpeechDraftSnapshot, timeline::selection::TimelineSelection};

pub(super) const HISTORY_BATCH: usize = 100;

pub(super) struct HistoryWindow {
    timeline: Option<TimelineSelection>,
    total: usize,
    limit: usize,
}

impl Default for HistoryWindow {
    fn default() -> Self {
        Self { timeline: None, total: 0, limit: HISTORY_BATCH }
    }
}

impl HistoryWindow {
    pub fn observe(&mut self, timeline: TimelineSelection, total: usize, at_bottom: bool) -> bool {
        let reset = self.timeline != Some(timeline) || total == 0;
        if reset {
            self.limit = HISTORY_BATCH;
        } else if !at_bottom {
            self.limit = self.limit.saturating_add(total.saturating_sub(self.total));
        }
        self.timeline = Some(timeline);
        self.total = total;
        self.limit = self.limit.min(total.max(HISTORY_BATCH));
        reset
    }

    pub fn start(&self, len: usize) -> usize {
        len.saturating_sub(self.limit)
    }

    pub fn reveal_older(&mut self) {
        self.limit = self.limit.saturating_add(HISTORY_BATCH).min(self.total);
    }
}

#[derive(Default)]
pub(super) struct DraftSync {
    ticket: u64,
    pending: Option<u64>,
    revision: Option<u64>,
    deferred: Option<SpeechDraftSnapshot>,
    rejected: bool,
}

impl DraftSync {
    pub fn reset_selection(&mut self) {
        let ticket = self.ticket;
        *self = Self { ticket, ..Self::default() };
    }

    pub fn begin(&mut self) -> u64 {
        self.ticket = self.ticket.checked_add(1).expect("draft ticket exhausted");
        self.pending = Some(self.ticket);
        self.rejected = false;
        self.ticket
    }

    pub fn awaiting(&self, ticket: u64) -> bool {
        self.pending == Some(ticket)
    }

    pub fn rejected(&self) -> bool { self.rejected }

    pub fn reject(&mut self, ticket: u64) {
        if self.awaiting(ticket) {
            self.pending = None;
            self.rejected = true;
        }
    }

    pub fn observe(&mut self, snapshot: SpeechDraftSnapshot) -> Option<String> {
        if self.revision.is_some_and(|r| snapshot.revision <= r) {
            return None;
        }
        if self.pending.is_some() || self.rejected {
            if self.deferred.as_ref().is_none_or(|old| snapshot.revision > old.revision) {
                self.deferred = Some(snapshot);
            }
            return None;
        }
        self.revision = Some(snapshot.revision);
        Some(snapshot.draft)
    }

    pub fn acknowledge(&mut self, ticket: u64, receipt: SpeechDraftSnapshot) -> Option<String> {
        if !self.awaiting(ticket) { return None; }
        self.pending = None;
        self.rejected = false;
        let latest = self.deferred.take().filter(|v| v.revision > receipt.revision).unwrap_or(receipt);
        if self.revision.is_some_and(|r| latest.revision < r) { return None; }
        self.revision = Some(latest.revision);
        Some(latest.draft)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neuromita::{character::CharacterId, presentation::ChatSelection, timeline::domain::BranchId};

    fn draft(revision: u64, text: &str) -> SpeechDraftSnapshot {
        SpeechDraftSnapshot { selection: ChatSelection { character: CharacterId::Crazy, revision: 1 }, revision, draft: text.into() }
    }

    #[test]
    fn draft_receipts_reconcile_latest_observation_without_replaying_superseded_edits() {
        let mut sync = DraftSync::default();
        assert_eq!(sync.observe(draft(1,"before")).as_deref(),Some("before"));
        let first = sync.begin();
        let second = sync.begin();
        assert_eq!(sync.acknowledge(first,draft(2,"first")),None);
        assert_eq!(sync.observe(draft(4,"new voice")),None);
        assert_eq!(sync.observe(draft(3,"second")),None);
        assert_eq!(sync.acknowledge(second,draft(3,"second")).as_deref(),Some("new voice"));
        assert_eq!(sync.observe(draft(3,"second")),None);
        let noop = sync.begin();
        assert_eq!(sync.acknowledge(noop,draft(4,"new voice")).as_deref(),Some("new voice"));
    }

    #[test]
    fn rejected_draft_keeps_local_input_and_retry_does_not_accept_old_receipts() {
        let mut sync = DraftSync::default();
        let first = sync.begin();
        let failed = sync.begin();
        sync.reject(failed);
        assert!(sync.rejected());
        assert_eq!(sync.observe(draft(2,"older server input")),None);
        assert_eq!(sync.acknowledge(first,draft(2,"older server input")),None);
        let retry = sync.begin();
        assert!(!sync.rejected());
        assert_eq!(sync.acknowledge(retry,draft(3,"corrected input")).as_deref(),Some("corrected input"));
        let old_selection = sync.begin();
        sync.reset_selection();
        let new_selection = sync.begin();
        assert!(new_selection > old_selection);
        assert_eq!(sync.acknowledge(old_selection,draft(4,"stale")),None);
    }

    #[test]
    fn history_window_is_bounded_and_resets_on_branch_or_clear() {
        let mut history = HistoryWindow::default();
        let timeline = TimelineSelection { branch_id: BranchId(uuid::Uuid::new_v4()), generation: 1 };
        history.observe(timeline,350,true);
        assert_eq!(history.start(350),250);
        history.reveal_older();
        assert_eq!(history.start(350),150);
        history.observe(timeline,355,false);
        assert_eq!(history.start(355),150);
        history.observe(timeline,356,true);
        assert_eq!(history.start(356),151);
        history.observe(TimelineSelection{generation:2,..timeline},356,false);
        assert_eq!(history.start(356),256);
        history.reveal_older();
        history.observe(TimelineSelection{generation:2,..timeline},0,false);
        history.observe(TimelineSelection{generation:2,..timeline},180,true);
        assert_eq!(history.start(180),80);
    }
}
