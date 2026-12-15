//! UI projection of the Core-owned DSP cache operation. A ticket belongs to exactly one phase.
use super::State;
use crate::desktop_common::contracts::Command;
use neuromita::{game_link::BeatCacheView, music::batch::BatchSummary};
use rune::LiveText;
use uuid::Uuid;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Operation {
    #[default]
    Idle,
    Refresh(Uuid),
    Index(Uuid),
    Cancelling(Uuid),
}

pub(crate) struct BeatCacheUi {
    operation: Operation,
    pub(in crate::desktop) folder: super::super::resource_state::FolderWork,
    pub view: Option<Result<BeatCacheView, String>>,
    summary: Option<BatchSummary>,
    text: LiveText,
    pub result: Option<Result<BatchSummary, String>>,
}

impl Default for BeatCacheUi {
    fn default() -> Self {
        Self {
            operation: Operation::Idle,
            folder: Default::default(),
            view: None,
            summary: None,
            text: LiveText::new(""),
            result: None,
        }
    }
}

impl BeatCacheUi {
    pub fn ticket(&self) -> Option<Uuid> {
        match self.operation {
            Operation::Idle => None,
            Operation::Refresh(id) | Operation::Index(id) | Operation::Cancelling(id) => Some(id),
        }
    }
    pub fn indexing(&self) -> bool {
        matches!(
            self.operation,
            Operation::Index(_) | Operation::Cancelling(_)
        )
    }
    pub fn cancelling(&self) -> bool {
        matches!(self.operation, Operation::Cancelling(_))
    }
    pub fn summary(&self) -> Option<BatchSummary> {
        self.summary
    }
    pub fn text(&self) -> &LiveText {
        &self.text
    }

    pub fn begin(&mut self, ticket: Uuid, index: bool) {
        debug_assert!(self.ticket().is_none());
        self.operation = if index {
            Operation::Index(ticket)
        } else {
            Operation::Refresh(ticket)
        };
        if index {
            self.summary = None;
            self.result = None;
        }
    }
    fn cancellation_requested(&mut self, ticket: Uuid) {
        if self.operation == Operation::Index(ticket) {
            self.operation = Operation::Cancelling(ticket);
        }
    }
    fn publish(&mut self, summary: BatchSummary) -> bool {
        if self.summary == Some(summary) {
            return false;
        }
        let first = self.summary.is_none();
        self.summary = Some(summary);
        self.text.set_instant(format!(
            "{} / {} / {} / {}",
            summary.scanned, summary.cache_hits, summary.generated, summary.failed
        ));
        first
    }
    /// A valid first sample changes tree structure; later samples are live text publications.
    pub fn observe_progress(&mut self, ticket: Uuid, summary: BatchSummary) -> bool {
        if self.ticket() != Some(ticket) || !self.indexing() {
            return false;
        }
        self.publish(summary)
    }
    pub fn finish(
        &mut self,
        ticket: Uuid,
        result: Option<Result<BatchSummary, String>>,
        view: Result<BeatCacheView, String>,
    ) -> bool {
        if self.ticket() != Some(ticket) {
            return false;
        }
        self.operation = Operation::Idle;
        if let Some(result) = result {
            if let Ok(summary) = &result {
                self.publish(*summary);
            }
            self.result = Some(result);
        }
        self.view = Some(view);
        true
    }
    pub fn interrupt(&mut self) {
        self.operation = Operation::Idle;
        self.folder = Default::default();
        self.view = None;
        self.summary = None;
        self.result = None;
    }
}

impl State {
    pub(in crate::desktop) fn beat_folder_visible(&self, epoch: u64) -> bool {
        self.navigation_epoch() == epoch && self.page == super::super::state::Page::Settings
            && self.settings_ui.tab == super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Games)
            && !self.onboarding.requires_consent && !self.onboarding.requires_guide && self.standard_editable()
    }

    pub(in crate::desktop) fn choose_beat_folder(&mut self, epoch: u64, expected: neuromita::settings::BeatSettings, tx: &mut rune::Tx) {
        if !self.beat_folder_visible(epoch) || !self.settings.as_ref().is_some_and(|s| s.values.beats == expected) {
            tx.live_only(); return;
        }
        tx.open_folder(rune::FileDialogOptions::default(), move |s: &mut State, result, tx| {
            if !s.beat_folder_visible(epoch) || !s.settings.as_ref().is_some_and(|v| v.values.beats == expected) {
                tx.live_only(); return;
            }
            match result {
                Ok(Some(path)) => {
                    let mut next = expected;
                    next.media_root = Some(path);
                    s.save_standard(neuromita::presentation::StandardSettingsEdit::Beats(next));
                }
                Ok(None) => tx.live_only(),
                Err(e) => s.error = Some(e.to_string()),
            }
        });
    }

    pub fn beat_cache(&mut self, index: bool) {
        if !self.engine_live() || self.beat_ui.ticket().is_some() {
            return;
        }
        let ticket = Uuid::new_v4();
        if self.dispatch(Command::BeatCache(ticket, index)) {
            self.beat_ui.begin(ticket, index);
        }
    }
    pub fn cancel_beat_index(&mut self) {
        if let Operation::Index(ticket) = self.beat_ui.operation {
            if self.dispatch(Command::CancelBeatIndex(ticket)) {
                self.beat_ui.cancellation_requested(ticket);
            }
        }
    }
}
