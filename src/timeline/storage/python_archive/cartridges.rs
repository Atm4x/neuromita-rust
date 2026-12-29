//! Virtual speakers have no CharacterId. Keep the source audience and relation
//! names on the receipt, outside the message fields used to build Mita prompts.
use super::{InspectedPythonArchive, PythonArchiveError, PythonEvent};
use crate::identity::CharacterId;
use crate::timeline::domain::{CausalLink, CausalRelation, EventDraft, EventKind};
use std::collections::{BTreeMap, HashMap};

// Python domain/cartridge_catalog.py and GameLink CartridgeSession::valid_character.
pub(crate) fn valid_id(key: &str) -> bool {
    matches!(key, "Cart_portal" | "Cart_divan")
        || key.strip_prefix("Cartridge_").is_some_and(|id| {
            (1..=64).contains(&id.len())
                && id.as_bytes()[0].is_ascii_lowercase()
                && id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
}

pub(super) fn canonical_observers(
    source: &InspectedPythonArchive,
) -> Result<BTreeMap<String, CharacterId>, PythonArchiveError> {
    source
        .identities
        .observer_ids
        .iter()
        .filter(|key| !valid_id(key))
        .map(|key| {
            CharacterId::parse(key)
                .map(|id| (key.clone(), id))
                .ok_or(PythonArchiveError::Invalid(
                    "unknown canonical Python observer",
                ))
        })
        .collect()
}

fn virtual_actor(event: &PythonEvent) -> bool {
    event.actor_id.as_deref().is_some_and(valid_id)
}

pub(super) fn native_kind(event: &PythonEvent, kind: EventKind, no_characters: bool) -> EventKind {
    use EventKind::*;
    match kind {
        CharacterMessage | CharacterObservation if virtual_actor(event) => SessionNote,
        CharacterJoined | CharacterLeft if virtual_actor(event) => UnityEvent,
        CharacterContextReset | CharacterKnowledgeRevealed | MessageHidden | MessageRestored
            if no_characters =>
        {
            UnityEvent
        }
        // Keep the nested message visible to archive asset traversal.
        MessageRevised if no_characters => SessionNote,
        _ => kind,
    }
}

pub(super) fn causal_links(
    event: &PythonEvent,
    events: &HashMap<&str, &PythonEvent>,
    links: &mut Vec<CausalLink>,
) {
    // Rust permits replies only from native characters and only to messages.
    // Python validation already proved target visibility before this projection.
    let mut changed = false;
    for (link, (_, target)) in links.iter_mut().zip(&event.links) {
        if (link.relation == CausalRelation::ReplyTo && virtual_actor(events[target.as_str()]))
            || (matches!(
                link.relation,
                CausalRelation::ReplyTo | CausalRelation::ReactTo
            ) && virtual_actor(event))
        {
            link.relation = CausalRelation::CausedBy;
            changed = true;
        }
    }
    if changed {
        let mut seen = std::collections::HashSet::new();
        links.retain(|link| seen.insert(*link));
    }
}

pub(super) fn needs_audit(event: &PythonEvent, draft: &EventDraft) -> bool {
    virtual_actor(event)
        || event.observers.iter().any(|key| valid_id(key))
        || (event
            .links
            .iter()
            .any(|(relation, _)| relation == "reply_to")
            && !draft
                .links
                .iter()
                .any(|link| link.relation == CausalRelation::ReplyTo))
}

#[cfg(feature = "sqlite-system")]
mod history {
    use super::*;
    use crate::settings::SettingsInstanceLease;
    use crate::timeline::selection::TimelineSelectionRepository;
    use crate::timeline::storage::{SqliteTimelineRepository, python_archive::BoundPythonArchive};
    use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
    use serde_json::{Value, json};
    use std::{error::Error, path::Path};

    type Result<T> = std::result::Result<T, Box<dyn Error>>;

    // The full journal stays in Timeline. Only this disposable projection is
    // bounded by CartridgeRuntime::restore's wire limits.
    const MAX_HISTORY: usize = 40;
    const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;

    struct Line<'a> {
        role: &'static str,
        content: Option<&'a Value>,
        visible: bool,
    }

    #[derive(Default)]
    struct History<'a> {
        positions: HashMap<&'a str, usize>,
        lines: Vec<Line<'a>>,
    }

    impl<'a> History<'a> {
        fn learn(&mut self, owner: &str, event: &'a PythonEvent) {
            if !matches!(
                event.kind.as_str(),
                "PlayerMessage" | "CharacterMessage" | "CharacterObservation"
            ) || self.positions.contains_key(event.event_id.as_str())
            {
                return;
            }
            self.positions.insert(&event.event_id, self.lines.len());
            let own = event.kind == "CharacterMessage" && event.actor_id.as_deref() == Some(owner);
            self.lines.push(Line {
                role: if own { "assistant" } else { "user" },
                content: event
                    .payload
                    .get("content")
                    .or_else(|| event.payload.pointer("/message/content")),
                visible: true,
            });
        }

        fn observe(
            &mut self,
            owner: &str,
            event: &'a PythonEvent,
            events: &HashMap<&str, &'a PythonEvent>,
        ) {
            match event.kind.as_str() {
                "CharacterContextReset" => *self = Self::default(),
                "EventObserved" => {
                    for (relation, id) in &event.links {
                        if relation == "observes" {
                            self.learn(owner, events[id.as_str()]);
                        }
                    }
                }
                "MessageHidden" => {
                    for id in event.payload["event_ids"]
                        .as_array()
                        .expect("validated targets")
                    {
                        if let Some(pos) = id.as_str().and_then(|id| self.positions.get(id)) {
                            self.lines[*pos].visible = false;
                        }
                    }
                }
                "MessageRevised" | "MessageRestored" => {
                    if let Some(pos) = event.payload["event_id"]
                        .as_str()
                        .and_then(|id| self.positions.get(id))
                    {
                        let line = &mut self.lines[*pos];
                        if event.kind == "MessageRevised" {
                            line.content = event.payload.pointer("/message/content");
                        }
                        line.visible = true;
                    }
                }
                _ => self.learn(owner, event),
            }
        }

        fn snapshot(&self) -> Result<Value> {
            let mut rows = Vec::new();
            for line in self
                .lines
                .iter()
                .rev()
                .filter(|line| line.visible)
                .take(MAX_HISTORY)
            {
                let content = match line.content {
                    Some(Value::String(text)) => text.clone(),
                    Some(value) => serde_json::to_string(value)?,
                    None => String::new(),
                };
                if content.len() > MAX_LINE_BYTES {
                    return Err("Cartridge line exceeds GameLink restore limit".into());
                }
                rows.push(json!({"role":line.role, "content":content}));
            }
            rows.reverse();
            Ok(Value::Array(rows))
        }
    }

    fn visit_snapshots(
        source: &InspectedPythonArchive,
        mut visit: impl FnMut(&str, &str, &str, Value) -> Result<()>,
    ) -> Result<()> {
        let branches = source
            .envelope
            .branches
            .iter()
            .map(|branch| (branch.branch_id.as_str(), branch))
            .collect::<HashMap<_, _>>();
        let events = source
            .envelope
            .events
            .iter()
            .map(|event| (event.event_id.as_str(), event))
            .collect::<HashMap<_, _>>();
        let ids = source
            .identities
            .events
            .iter()
            .map(|event| (event.source.as_str(), event.candidate_uuid))
            .collect::<HashMap<_, _>>();
        let mut streams = HashMap::<_, Vec<_>>::new();
        for event in &source.envelope.events {
            if event.kind == "Checkpoint" || event.observers.iter().any(|id| valid_id(id)) {
                streams
                    .entry(event.branch_id.as_str())
                    .or_default()
                    .push(event);
            }
        }
        for stream in streams.values_mut() {
            stream.sort_by_key(|event| event.sequence);
        }
        for identity in &source.identities.branches {
            let branch = identity.candidate_uuid.to_string();
            let mut cursor = branches[identity.source.as_str()];
            let mut ceiling = cursor.head_sequence;
            let mut lineage = Vec::new();
            loop {
                lineage.push((cursor.branch_id.as_str(), ceiling));
                let Some(parent) = cursor.parent_branch_id.as_deref() else {
                    break;
                };
                ceiling = cursor.fork_sequence;
                cursor = branches[parent];
            }
            let mut histories = BTreeMap::<&str, History<'_>>::new();
            let mut save =
                |checkpoint: &str, histories: &BTreeMap<&str, History<'_>>| -> Result<()> {
                    for (owner, history) in histories {
                        let rows = history.snapshot()?;
                        if rows.as_array().is_some_and(|lines| !lines.is_empty()) {
                            visit(&branch, checkpoint, owner, rows)?;
                        }
                    }
                    Ok(())
                };
            for (id, through) in lineage.into_iter().rev() {
                for &event in streams
                    .get(id)
                    .into_iter()
                    .flatten()
                    .take_while(|e| e.sequence <= through)
                {
                    for owner in event.observers.iter().filter(|key| valid_id(key)) {
                        histories
                            .entry(owner)
                            .or_default()
                            .observe(owner, event, &events);
                    }
                    if id == identity.source && event.kind == "Checkpoint" {
                        save(&ids[event.event_id.as_str()].to_string(), &histories)?;
                    }
                }
            }
            save("", &histories)?;
        }
        Ok(())
    }

    impl BoundPythonArchive<'_> {
        /// As with stage_profile_with_extras, discard the entire offline stage
        /// on error. Never change selection to write a different branch's history.
        pub fn stage_canonical_profile_with_extras(
            &self,
            root: &Path,
            branch: Option<&str>,
            extras: &[Self],
        ) -> Result<Value> {
            if std::iter::once(self).chain(extras).any(|a| !a.canonical) {
                return Err("Expected canonical Python owners".into());
            }
            self.stage_profile_with_cartridges(root, branch, extras)
        }

        /// Explicitly bound Hardcore histories may coexist with a canonical
        /// Sandbox. Only the latter may contribute cartridge observations.
        pub fn stage_profile_with_cartridges(
            &self,
            root: &Path,
            branch: Option<&str>,
            extras: &[Self],
        ) -> Result<Value> {
            let archives = std::iter::once(self).chain(extras);
            let (mut shared, mut private, mut replies) = (0usize, 0usize, 0usize);
            for archive in archives.clone() {
                if !archive.canonical
                    && archive
                        .source
                        .identities
                        .observer_ids
                        .iter()
                        .any(|key| valid_id(key))
                {
                    return Err("Cartridges require canonical Python owners".into());
                }
                for event in &archive.source.envelope.events {
                    let count = event.observers.iter().filter(|key| valid_id(key)).count();
                    if count > 0 {
                        if count == event.observers.len() {
                            private += 1;
                        } else {
                            shared += 1;
                        }
                    }
                    if event.kind == "CharacterMessage" && virtual_actor(event) {
                        replies += 1;
                    }
                }
            }
            let mut report = self.stage_profile_with_extras(root, branch, extras)?;
            report["cartridge_shared_events"] = json!(shared);
            report["cartridge_only_events"] = json!(private);
            report["cartridge_replies"] = json!(replies);
            report["cartridge_history_rows"] = json!(0);
            if shared + private == 0 {
                return Ok(report);
            }
            let root = root.canonicalize()?;
            let _lease = SettingsInstanceLease::acquire(&root)?;
            let path = root.join("timeline.sqlite3");
            let repo = SqliteTimelineRepository::open(&path)?;
            let mut db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
            db.pragma_update(None, "foreign_keys", true)?;
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let selection = repo.selection()?.ok_or("Missing staged selection")?;
            if report["branch_id"] != json!(selection.branch_id.0)
                || tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM timeline_unity_cartridges)",
                    [],
                    |r| r.get::<_, bool>(0),
                )?
            {
                return Err("Staged cartridge destination changed".into());
            }
            let store = repo.archive_snapshot()?;
            for archive in archives.clone().filter(|a| a.canonical) {
                if !archive
                    .source
                    .check_memory(&store, &archive.observers, true)?
                    .1
                {
                    return Err("Staged canonical session changed".into());
                }
                visit_snapshots(archive.source, |branch, checkpoint, owner, rows| {
                    tx.execute(
                        "INSERT INTO timeline_unity_cartridges(branch_id,checkpoint_id,character_id,lines_json)
                         VALUES(?1,?2,?3,?4)",
                        params![branch, checkpoint, owner, serde_json::to_string(&rows)?],
                    )?;
                    Ok(())
                })?;
            }
            drop(store);
            tx.commit()?;
            drop(db);
            let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let mut expected = json!({});
            let selected_branch = selection.branch_id.0.to_string();
            let mut count = 0usize;
            for archive in archives.filter(|a| a.canonical) {
                visit_snapshots(archive.source, |branch, checkpoint, owner, rows| {
                    let saved: String = db.query_row(
                        "SELECT lines_json FROM timeline_unity_cartridges
                         WHERE branch_id=?1 AND checkpoint_id=?2 AND character_id=?3",
                        [branch, checkpoint, owner],
                        |r| r.get(0),
                    )?;
                    if serde_json::from_str::<Value>(&saved)? != rows {
                        return Err("Cartridge snapshot changed on reopen".into());
                    }
                    if checkpoint.is_empty() && branch == selected_branch {
                        expected[owner] = rows;
                    }
                    count += 1;
                    Ok(())
                })?;
            }
            let actual: i64 =
                db.query_row("SELECT count(*) FROM timeline_unity_cartridges", [], |r| {
                    r.get(0)
                })?;
            if usize::try_from(actual)? != count || repo.cartridge_histories(selection)? != expected
            {
                return Err("Cartridge history replay mismatch".into());
            }
            report["cartridge_history_rows"] = json!(count);
            Ok(report)
        }
    }
}
