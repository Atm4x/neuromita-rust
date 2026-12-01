//! Disposable, selection-scoped presentation of accepted Timeline messages.
use neuromita::{
    timeline::{EventId, domain::{MessageRole, ProjectedMessage, TimelineAssetRef, TimelineMessagePart, parse_message_content}},
    turn::ResponseSegment,
};
use rune::{Image, PointerPress, TextEdit};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct MessageUi {
    expanded: HashSet<EventId>,
    collapsed_series: HashSet<EventId>,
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

pub(super) fn image_reference(message: &ProjectedMessage, part: usize) -> Option<TimelineAssetRef> {
    match parse_message_content(message.fields.get("content")?).ok()?.into_iter().nth(part)? {
        TimelineMessagePart::Image { asset } => Some(asset),
        _ => None,
    }
}

impl MessageUi {
    pub fn expanded(&self, id: EventId) -> bool { self.expanded.contains(&id) }

    pub fn toggle(&mut self, id: EventId) {
        if !self.expanded.remove(&id) { self.expanded.insert(id); }
    }

    pub fn series_expanded(&self, id: EventId) -> bool { !self.collapsed_series.contains(&id) }

    pub fn toggle_series(&mut self, id: EventId) {
        if !self.collapsed_series.remove(&id) {
            self.collapsed_series.insert(id);
            self.thumbnails.hide_series(id);
        }
    }

    pub fn observe(&mut self, messages: &[ProjectedMessage], reset: bool) {
        if reset { *self = Self::default(); return; }
        self.thumbnails.observe(messages);
        if !self.expanded.is_empty() || !self.collapsed_series.is_empty() || self.menu.is_some() || self.edit.is_some() {
            let visible = messages.iter().map(|message| message.event_id).collect::<HashSet<_>>();
            self.expanded.retain(|id| visible.contains(id));
            self.collapsed_series.retain(|id| visible.contains(id));
            if self.menu.is_some_and(|(id, ..)| !visible.contains(&id)) { self.menu = None; }
            if self.edit.as_ref().is_some_and(|edit| !visible.contains(&edit.event)) { self.edit = None; }
        }
        if self.image.as_ref().is_some_and(|image| !messages.iter().any(|message| message.event_id == image.event && image_reference(message,image.part).as_ref() == Some(&image.asset))) { self.image = None; }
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
