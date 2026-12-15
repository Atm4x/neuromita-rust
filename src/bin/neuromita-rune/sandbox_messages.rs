//! Disposable, selection-scoped presentation of accepted Timeline messages.
use neuromita::{
    timeline::{EventId, domain::{MessageRole, ProjectedMessage, TimelineAssetRef, TimelineMessagePart, parse_message_content}},
    turn::ResponseSegment,
};
use rune::{Image, PointerPress, TextEdit};
use super::sandbox_projection::HistoryRows;
use std::collections::HashSet;

/// A virtual row's callbacks belong to one mounted conversation, not just an
/// event ID. The same selection can survive a trip to another page.
#[derive(Clone, Copy)]
pub(super) struct MessageScope {
    origin: Option<crate::desktop_common::contracts::ChatOrigin>,
    selection: neuromita::timeline::selection::TimelineSelection,
    navigation: u64,
}

impl MessageScope {
    pub fn new(s: &super::state::State, snapshot: &neuromita::presentation::ConversationSnapshot) -> Self {
        Self { origin: s.origin(), selection: snapshot.selection, navigation: s.navigation_epoch() }
    }

    pub fn current(self, s: &super::state::State) -> bool {
        s.page == super::state::Page::Sandbox && s.navigation_epoch() == self.navigation
            && s.origin() == self.origin && s.sandbox_ui.conversation.snapshot().is_some_and(|v| v.selection == self.selection)
    }

    pub fn message(self, s: &super::state::State, id: EventId) -> Option<&ProjectedMessage> {
        if !self.current(s) { return None; }
        let snapshot = s.sandbox_ui.conversation.snapshot()?;
        let message = s.sandbox_ui.conversation.history().message(snapshot,id)?;
        (message.role != MessageRole::System || s.settings.as_ref().is_none_or(|v| v.values.interface.chat_presentation.show_system_messages)).then_some(message)
    }
}

#[derive(Default)]
pub(super) struct MessageUi {
    expanded: HashSet<EventId>,
    expanded_series: HashSet<EventId>,
    pub thumbnails: super::sandbox_thumbnails::Thumbnails,
    pub menu: Option<(EventId, usize, PointerPress)>,
    pub edit: Option<MessageEdit>,
    pub image: Option<MessageImage>,
}

pub(super) struct MessageEdit {
    pub event: EventId,
    pub fence: neuromita::request::TimelineFence,
    pub original: String,
    pub text: TextEdit,
}

pub(super) struct MessageImage {
    pub event: EventId,
    pub part: usize,
    pub asset: TimelineAssetRef,
    pub ticket: uuid::Uuid,
    pub result: Option<Result<Image, String>>,
}

/// Keep canonical timestamps in UTC; only the UI projection applies host time zone rules.
pub(super) fn format_timestamp(unix_ms: u64, zone: Option<chrono_tz::Tz>) -> Option<(String, String)> {
    let time = chrono::DateTime::from_timestamp_millis(i64::try_from(unix_ms).ok()?)?;
    if let Some(zone) = zone {
        let local = time.with_timezone(&zone);
        Some((local.format("%H:%M").to_string(),format!("{} · {zone}",local.format("%Y-%m-%d %H:%M:%S %:z"))))
    } else {
        Some((time.format("%H:%M").to_string(),format!("{} UTC",time.format("%Y-%m-%d %H:%M:%S"))))
    }
}

pub(super) fn image_reference(message: &ProjectedMessage, part: usize) -> Option<TimelineAssetRef> {
    match parse_message_content(message.fields.get("content")?).ok()?.into_iter().nth(part)? {
        TimelineMessagePart::Image { asset } => Some(asset),
        _ => None,
    }
}

impl MessageUi {
    pub fn selection_changed(&mut self) {
        self.menu=None; self.edit=None; self.image=None;
        self.thumbnails.selection_changed();
    }

    pub fn expanded(&self, id: EventId) -> bool { self.expanded.contains(&id) }

    pub fn toggle(&mut self, id: EventId) {
        if !self.expanded.remove(&id) { self.expanded.insert(id); }
    }

    pub fn series_expanded(&self, id: EventId) -> bool { self.expanded_series.contains(&id) }

    pub fn toggle_series(&mut self, id: EventId) {
        if self.expanded_series.remove(&id) {
            self.thumbnails.hide_series(id);
        } else {
            self.expanded_series.insert(id);
        }
    }

    pub fn observe(&mut self, snapshot:&neuromita::presentation::ConversationSnapshot, history:&HistoryRows, reset:bool, fence:neuromita::request::TimelineFence) {
        if reset {*self=Self::default();}
        let lookup=|id| history.message(snapshot,id);
        self.thumbnails.observe(fence,lookup);
        self.expanded.retain(|id|lookup(*id).is_some());
        self.expanded_series.retain(|id|lookup(*id).is_some());
        if self.menu.is_some_and(|(id,index,_)|lookup(id).is_none_or(|m|{
            let groups=segments(m).as_deref().map(speech_groups).unwrap_or_default();
            index>=groups.len().max(1)
        })) {self.menu=None;}
        if self.edit.as_ref().is_some_and(|edit|lookup(edit.event).is_none()) {self.edit=None;}
        if self.image.as_ref().is_some_and(|image|lookup(image.event).and_then(|m|image_reference(m,image.part)).as_ref()!=Some(&image.asset)) {self.image=None;}
    }
}

pub(super) fn segments(message: &ProjectedMessage) -> Option<Vec<ResponseSegment>> {
    if message.role != MessageRole::Assistant { return None; }
    let content = message.fields.get("content")?;
    if !content.is_array() { return None; }
    let segments: Vec<ResponseSegment> = serde_json::from_value(content.clone()).ok()?;
    (!segments.is_empty()).then_some(segments)
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct SpeechGroup {
    pub target: String,
    pub text: String,
}

pub(super) fn speech_groups(segments: &[ResponseSegment]) -> Vec<SpeechGroup> {
    let mut groups: Vec<SpeechGroup> = Vec::new();
    for segment in segments {
        let text = segment.text.trim();
        if text.is_empty() { continue; }
        let target = segment.target.as_deref().filter(|target| !target.is_empty()).unwrap_or("Player");
        if let Some(group) = groups.last_mut().filter(|group| group.target.eq_ignore_ascii_case(target)) {
            group.text.push(' ');
            group.text.push_str(text);
        } else {
            groups.push(SpeechGroup { target: target.into(), text: text.into() });
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_use_historical_offsets_and_explicit_utc_fallback() {
        let winter=chrono::DateTime::parse_from_rfc3339("2026-01-01T10:00:00Z").unwrap().timestamp_millis() as u64;
        let summer=chrono::DateTime::parse_from_rfc3339("2026-07-01T10:00:00Z").unwrap().timestamp_millis() as u64;
        let zone=Some(chrono_tz::Europe::Amsterdam);
        assert_eq!(format_timestamp(winter,zone).unwrap().0,"11:00");
        assert_eq!(format_timestamp(summer,zone).unwrap().0,"12:00");
        assert!(format_timestamp(summer,zone).unwrap().1.contains("+02:00"));
        assert!(format_timestamp(summer,None).unwrap().1.ends_with("UTC"));
        assert!(format_timestamp(u64::MAX,None).is_none());
    }

    #[test]
    fn grouping_preserves_consecutive_recipients_and_ignores_empty_segments() {
        let make = |text: &str, target: Option<&str>| ResponseSegment { text: text.into(), target: target.map(str::to_owned), ..Default::default() };
        let groups = speech_groups(&[
            make("One", None), make(" two ", Some("player")), make("  ", Some("Kind")),
            make("Three", Some("Kind")), make("Four", None),
        ]);
        assert_eq!(groups, vec![
            SpeechGroup { target: "Player".into(), text: "One two".into() },
            SpeechGroup { target: "Kind".into(), text: "Three".into() },
            SpeechGroup { target: "Player".into(), text: "Four".into() },
        ]);
    }
}
