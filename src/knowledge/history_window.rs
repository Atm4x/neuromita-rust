//! Read-only, single-Timeline-prefix split between active conversation and older RAG history.
//! Neither side owns messages: membership always comes from the authorized MitaView.

use std::collections::BTreeSet;

use crate::{
    identity::{CharacterId, EventId},
    timeline::{
        domain::{BranchId, EventKind, MessageRole, ProjectedWorldEvent},
        view::MitaView,
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryWindow {
    character: CharacterId,
    branch: BranchId,
    through: u64,
    active: BTreeSet<EventId>,
    archived: BTreeSet<EventId>,
}

pub(crate) fn is_activity(event: &ProjectedWorldEvent) -> bool {
    event.kind == EventKind::UnityEvent
        && event.actor.is_none()
        && event
            .payload
            .get("unity_activity")
            .is_some_and(|v| v.is_object())
        && event.payload.get("text").is_some_and(|v| v.is_string())
}

impl HistoryWindow {
    /// Retain the most recently learned conversational messages, plus any
    /// explicitly targeted older Reply/React message. Only typed Unity activities
    /// join the archive, without consuming conversational slots.
    pub fn capture(view: &MitaView, focus: Option<EventId>, active_messages: usize) -> Self {
        let mut messages = view.messages();
        messages.sort_by(|left, right| {
            left.learned_at
                .cmp(&right.learned_at)
                .then_with(|| left.event_id.cmp(&right.event_id))
        });
        let eligible = messages
            .iter()
            .filter(|message| {
                matches!(message.role, MessageRole::User | MessageRole::Assistant)
                    && message.unity_action_receipt().is_none()
            })
            .collect::<Vec<_>>();
        let mut active = eligible
            .iter()
            .rev()
            .take(active_messages)
            .map(|message| message.event_id)
            .collect::<BTreeSet<_>>();
        if let Some(focus) = focus
            && eligible.iter().any(|message| message.event_id == focus)
        {
            active.insert(focus);
        }
        let cutoff = eligible
            .iter()
            .rev()
            .find(|m| !active.contains(&m.event_id))
            .map(|m| m.learned_at);
        let mut archived: BTreeSet<_> = eligible
            .into_iter()
            .filter(|message| !active.contains(&message.event_id))
            .map(|message| message.event_id)
            .collect();
        // Bound unsolicited observations even during long periods without dialogue.
        let mut activities = view.world_events();
        activities.retain(is_activity);
        activities.sort_by_key(|e| (e.learned_at, e.event_id));
        for (i, event) in activities.into_iter().rev().enumerate() {
            if Some(event.event_id) == focus
                || (i < active_messages && cutoff.is_none_or(|last| event.learned_at >= last))
            {
                active.insert(event.event_id);
            } else {
                archived.insert(event.event_id);
            }
        }
        for message in &messages {
            if message.role == MessageRole::System {
                active.insert(message.event_id);
            }
        }
        Self {
            character: view.character(),
            branch: view.branch,
            through: view.through,
            active,
            archived,
        }
    }

    /// Disabling archive search must not promote old messages to the active dialogue.
    pub(crate) fn for_retrieval(
        view: &MitaView,
        focus: Option<EventId>,
        policy: crate::settings::HistoryGenerationSettings,
    ) -> Self {
        let mut window = Self::capture(view, focus, policy.active_messages.into());
        if !policy.search_history {
            window.archived.clear();
        }
        window
    }

    pub fn matches(&self, view: &MitaView) -> bool {
        self.character == view.character()
            && self.branch == view.branch
            && self.through == view.through
    }

    pub fn is_active(&self, id: EventId) -> bool {
        self.active.contains(&id)
    }

    pub fn is_archived(&self, id: EventId) -> bool {
        self.archived.contains(&id)
    }

    pub fn archived_count(&self) -> usize {
        self.archived.len()
    }
}
