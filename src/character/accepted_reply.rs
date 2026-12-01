//! Read-only disclosure of committed reply effects known to the selected character.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{
    character::state::CharacterStateDelta,
    identity::{CharacterId, EventId},
    memory::MemoryChange,
    reminders::{ReminderDeletion, ReminderRecord},
    timeline::domain::{self, CausalRelation, EventKind, KnownEvent, ProjectedMessage, MessageRole, TimelineError},
};

use super::projection::AcceptedStateChanges;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum AcceptedReplyEffect {
    Memory(MemoryChange),
    ReminderScheduled(ReminderRecord),
    ReminderUpdated(ReminderRecord),
    ReminderDeleted(ReminderDeletion),
    ReminderToolResult(String),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AcceptedReplyDetails {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_change: Option<CharacterStateDelta>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<AcceptedReplyEffect>,
}

pub(crate) type AcceptedReplies = BTreeMap<EventId, AcceptedReplyDetails>;

pub(crate) fn project_accepted_replies(
    character: CharacterId,
    known: &[KnownEvent],
    messages: &[ProjectedMessage],
    state_changes: &AcceptedStateChanges,
) -> Result<AcceptedReplies, TimelineError> {
    let visible: BTreeSet<_> = messages.iter()
        .filter(|message| message.role == MessageRole::Assistant && message.request_id.is_some())
        .map(|message| message.event_id)
        .collect();
    let accepted: BTreeSet<_> = known.iter()
        .filter(|event| visible.contains(&event.fact.draft.id)
            && domain::accepted_reply_request(&event.fact, character).is_some())
        .map(|event| event.fact.draft.id)
        .collect();
    let mut replies = AcceptedReplies::new();
    let mut effects: Vec<_> = known.iter().filter(|event| {
        let draft = &event.fact.draft;
        draft.actor.as_deref().and_then(CharacterId::parse) == Some(character)
            && matches!(draft.kind, EventKind::CharacterStateChanged | EventKind::CharacterMemoryChanged |
                EventKind::ReminderScheduled | EventKind::ReminderUpdated | EventKind::ReminderDeleted | EventKind::ReminderToolResult)
    }).collect();
    effects.sort_unstable_by_key(|event| event.fact.sequence);
    for event in effects {
        let draft = &event.fact.draft;
        let mut causes = draft.links.iter().filter(|link| link.relation == CausalRelation::CausedBy);
        let Some(cause) = causes.next().filter(|_| causes.next().is_none()) else { continue; };
        let reply = cause.event_id;
        if !accepted.contains(&reply) { continue; }
        if draft.kind == EventKind::CharacterStateChanged {
            if let Some(delta) = state_changes.get(&draft.id) {
                let total = replies.entry(reply).or_default().state_change.get_or_insert_with(Default::default);
                total.attitude += delta.attitude;
                total.boredom += delta.boredom;
                total.stress += delta.stress;
            }
            continue;
        }
        let effect = match draft.kind {
            EventKind::CharacterMemoryChanged => AcceptedReplyEffect::Memory(payload(draft,"change")?),
            EventKind::ReminderScheduled => AcceptedReplyEffect::ReminderScheduled(payload(draft,"reminder")?),
            EventKind::ReminderUpdated => AcceptedReplyEffect::ReminderUpdated(payload(draft,"reminder")?),
            EventKind::ReminderDeleted => AcceptedReplyEffect::ReminderDeleted(payload(draft,"deleted")?),
            EventKind::ReminderToolResult => AcceptedReplyEffect::ReminderToolResult(payload(draft,"content")?),
            _ => unreachable!("disclosure kinds are selected above"),
        };
        replies.entry(reply).or_default().effects.push(effect);
    }
    Ok(replies)
}

fn payload<T: serde::de::DeserializeOwned>(draft: &domain::EventDraft, field: &str) -> Result<T,TimelineError> {
    serde_json::from_value(draft.payload.get(field).cloned().ok_or(TimelineError::Invalid("missing accepted reply effect payload"))?)
        .map_err(|_|TimelineError::Invalid("invalid accepted reply effect payload"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        memory::{MemoryId, MemoryPriority, MemoryRecord},
        timeline::domain::{BranchId, CausalLink, EventDraft, SessionId, TimelineFact},
    };
    use serde_json::json;

    #[test]
    fn disclosures_require_visible_accepted_reply_own_known_effect_and_unique_cause() {
        let who = CharacterId::Crazy;
        let reply = EventId::new();
        let other = EventId::new();
        let session = SessionId::new();
        let branch = BranchId::new();
        let mut facts = Vec::new();
        let mut push = |mut draft: EventDraft, causes: &[EventId], actor: CharacterId| {
            draft.actor = Some(actor.to_string());
            draft.observers.insert(who);
            draft.links.extend(causes.iter().map(|event_id| CausalLink { relation: CausalRelation::CausedBy, event_id:*event_id }));
            facts.push(TimelineFact { session_id: session, branch_id: branch, sequence: facts.len() as u64 + 1, draft });
        };
        let make_reply = |id| {
            let mut draft = EventDraft::new(EventKind::CharacterMessage);
            draft.id = id;
            draft.payload.insert("content".into(), json!("Accepted reply"));
            draft.payload.insert("request_id".into(), json!(uuid::Uuid::new_v4()));
            draft
        };
        push(make_reply(reply), &[], who);
        push(make_reply(other), &[], who);
        let memory = MemoryChange::Upsert(MemoryRecord::fact(MemoryId::new(), MemoryPriority::Normal, "Accepted memory"));
        let memory_draft = || {
            let mut draft = EventDraft::new(EventKind::CharacterMemoryChanged);
            draft.payload.insert("change".into(), serde_json::to_value(&memory).unwrap());
            draft
        };
        push(memory_draft(), &[reply], who);
        push(memory_draft(), &[reply], CharacterId::Kind);
        push(memory_draft(), &[reply,other], who);
        push(memory_draft(), &[], who);
        push(memory_draft(), &[other], who);
        let mut tool = EventDraft::new(EventKind::ReminderToolResult);
        tool.payload.insert("content".into(), json!("Reminder created"));
        push(tool, &[reply], who);
        let known = domain::character_view(&facts, who);
        let messages: Vec<_> = domain::character_messages(&facts, who).into_iter().filter(|message| message.event_id != other).collect();
        let details = project_accepted_replies(who,&known,&messages,&Default::default()).unwrap();
        assert_eq!(details.len(),1);
        assert_eq!(details[&reply].effects,vec![AcceptedReplyEffect::Memory(memory),AcceptedReplyEffect::ReminderToolResult("Reminder created".into())]);
        assert!(details[&reply].state_change.is_none());
        assert!(project_accepted_replies(who,&known,&[],&Default::default()).unwrap().is_empty());
    }

    #[cfg(feature = "sqlite-system")]
    #[test]
    fn committed_disclosures_survive_sqlite_reopen_and_follow_message_visibility() {
        use crate::{
            identity::RequestId, interaction::TurnIntent,
            reminders::{DueSpec, LocalDateTime, LocalTimePolicy, ReminderChange, ReminderKind, ReminderProjection, RepeatRule, TimeZoneId, UtcInstant},
            timeline::{GeneratedReply, SessionTimeline, TimelineConfig, conversation::ConversationAudience, domain::{AppliedEffect, CharacterBehavior}, message_actions::MessageAction},
        };
        let who=CharacterId::Crazy;
        let database=std::env::temp_dir().join(format!("accepted-disclosure-{}.db",uuid::Uuid::new_v4()));
        let config=|| TimelineConfig::Persistent { database:database.clone() };
        let read=|timeline:&SessionTimeline, who| {
            let view=timeline.inspect_context_at(who,timeline.anchor()).unwrap();
            project_accepted_replies(who,&view.known,&view.view.messages(),&view.accepted_state_changes).unwrap()
        };
        let mut timeline=SessionTimeline::from_config(config()).unwrap();
        let input=EventId::new();
        timeline.publish_player_message(who,input,"Remember this".into()).unwrap();
        let turn=timeline.capture_turn(who,Some(input),timeline.anchor()).unwrap();
        let memory=MemoryChange::Upsert(MemoryRecord::fact(MemoryId::new(),MemoryPriority::Normal,"Committed memory"));
        let zone=TimeZoneId::utc();
        let reminder=ReminderProjection::empty(timeline.selection().branch_id,who).apply_create(
            who,ReminderKind::Reminder,"Committed reminder".into(),
            DueSpec::local(LocalDateTime::parse("2030-01-02T10:00:00").unwrap(),zone.clone()),
            RepeatRule::Once,LocalTimePolicy::LENIENT,&zone,UtcInstant::parse_rfc3339("2026-01-01T00:00:00Z").unwrap(),
        ).unwrap();
        let id=timeline.append_reply(GeneratedReply {
            request:RequestId::new(),intent:TurnIntent::Reply(input),turn,expected_revision:0,
            content:json!("Accepted"),audience:ConversationAudience::private_to(who),
            effects:vec![AppliedEffect::CharacterStateChanged(CharacterBehavior{attitude:63.0,boredom:9.0,stress:5.0}),
                AppliedEffect::CharacterMemoryChanged(memory.clone()),
                AppliedEffect::ReminderChanged(ReminderChange::Scheduled(reminder.clone())),
                AppliedEffect::ReminderToolResult("Reminder scheduled".into())],
        }).unwrap();
        let expected=AcceptedReplyDetails {
            state_change:Some(CharacterStateDelta{attitude:3.0,boredom:-1.0,stress:0.0}),
            effects:vec![AcceptedReplyEffect::Memory(memory),AcceptedReplyEffect::ReminderScheduled(reminder),AcceptedReplyEffect::ReminderToolResult("Reminder scheduled".into())],
        };
        assert_eq!(read(&timeline,who).get(&id),Some(&expected));
        assert!(read(&timeline,CharacterId::Kind).is_empty());
        drop(timeline);
        let mut timeline=SessionTimeline::from_config(config()).unwrap();
        assert_eq!(read(&timeline,who).get(&id),Some(&expected));
        timeline.change_message(timeline.selection(),who,EventId::new(),MessageAction::Hide{targets:vec![id]}).unwrap();
        assert!(read(&timeline,who).is_empty());
        timeline.change_message(timeline.selection(),who,EventId::new(),MessageAction::Restore{target:id}).unwrap();
        assert_eq!(read(&timeline,who).get(&id),Some(&expected));
        drop(timeline);
        for suffix in ["","-wal","-shm"] {let _=std::fs::remove_file(format!("{}{suffix}",database.display()));}
    }

}
