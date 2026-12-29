use super::*;
use crate::identity::CharacterId;
use crate::timeline::domain::{CausalRelation, EventKind, TimelineStore};

const CART: &str = "Cartridge_probe";

fn message(n: u64, actor: &str, observers: &[&str]) -> PythonEvent {
    PythonEvent {
        event_id: format!("e{n}"),
        session_id: "session".into(),
        branch_id: "main".into(),
        sequence: n,
        kind: if actor == "Player" {
            "PlayerMessage"
        } else {
            "CharacterMessage"
        }
        .into(),
        payload: json!({"message_id":format!("m{n}"), "content":format!("line {n}")}),
        actor_id: Some(actor.into()),
        observers: observers.iter().map(|id| id.to_string()).collect(),
        links: Vec::new(),
        occurred_at: "2026-01-02T03:04:05.123456Z".into(),
        schema_version: 1,
    }
}

fn inspect(mut events: Vec<PythonEvent>) -> InspectedPythonArchive {
    let mut branches = BTreeMap::new();
    let mut operations = Vec::new();
    for event in &events {
        let branch = branches
            .entry(&event.branch_id)
            .or_insert_with(|| PythonBranch {
                branch_id: event.branch_id.clone(),
                session_id: event.session_id.clone(),
                parent_branch_id: None,
                fork_sequence: 0,
                head_sequence: 0,
                checkpoint_id: None,
            });
        branch.head_sequence = branch.head_sequence.max(event.sequence);
        if event.kind == "BranchCreated" {
            branch.parent_branch_id = Some("main".into());
            branch.fork_sequence = event.sequence - 1;
            branch.checkpoint_id = Some(event.links[0].1.clone());
            continue;
        }
        operations.push(PythonOperation {
            branch_id: event.branch_id.clone(),
            key: event.event_id.clone(),
            intent: json!({"command":{"source":"fixture"}, "events":[canonical_intent(event)]}),
            event_ids: vec![event.event_id.clone()],
        });
    }
    let branches = branches.into_values().collect();
    events.reverse();
    let envelope = PythonEnvelope {
        archive_version: 1,
        session_id: "session".into(),
        root_branch_id: "main".into(),
        branches,
        events,
        operations,
        assets: vec![],
    };
    inspect_python_archive(&serde_json::to_vec(&envelope).unwrap()).unwrap()
}

#[test]
fn cartridge_binding_is_opt_in_and_never_guesses_an_owner() {
    let empty = TimelineStore::new();
    for key in ["Cart_portal", "Cart_divan", CART, "Cartridge_a1_"] {
        let source = inspect(vec![message(1, "Player", &[key])]);
        assert!(source.bind_memory(&empty, &BTreeMap::new()).is_err());
        let canonical = source.bind_canonical_memory(&empty).unwrap();
        assert!(canonical.provenance().observer_bindings.is_empty());
        let explicit = BTreeMap::from([(key.to_owned(), CharacterId::Kind)]);
        assert_eq!(
            source.bind_memory(&empty, &explicit).unwrap().observers,
            explicit
        );
    }
    for key in [
        "Cart_unknown",
        "Cartridge_",
        "Cartridge_X",
        "Cartridge_a-b",
        "kind",
        "Cartridge_2",
    ] {
        let source = inspect(vec![message(1, "Player", &[key])]);
        assert!(source.bind_canonical_memory(&empty).is_err());
    }
}

#[test]
fn cartridge_reply_and_native_response_keep_targets_without_synthetic_actors() {
    let mut reply = message(2, CART, &[CART, "Kind"]);
    reply.links = vec![
        ("react_to".into(), "e1".into()),
        ("caused_by".into(), "e1".into()),
    ];
    let mut response = message(3, "Kind", &["Kind"]);
    response.links = vec![("reply_to".into(), "e2".into())];
    let source = inspect(vec![message(1, "Player", &[CART]), reply, response]);
    let bound = source.bind_canonical_memory(&TimelineStore::new()).unwrap();
    let prepared = bound.prepare_canonical().unwrap();
    let fact = |key| {
        prepared
            .fact(crate::identity::EventId(
                mapped("event", "session", key).candidate_uuid,
            ))
            .unwrap()
    };
    let reply = &fact("e2").draft;
    assert_eq!(reply.kind, EventKind::SessionNote);
    assert_eq!(reply.actor.as_deref(), Some(CART));
    assert_eq!(reply.observers, BTreeSet::from([CharacterId::Kind]));
    assert_eq!(reply.links.len(), 1);
    assert_eq!(reply.links[0].event_id, fact("e1").draft.id);
    assert_eq!(fact("e3").draft.links[0].relation, CausalRelation::CausedBy);
    assert_eq!(fact("e3").draft.links[0].event_id, reply.id);
}

#[cfg(feature = "sqlite-system")]
mod sqlite {
    use super::*;
    use crate::timeline::{
        domain::{TimelineRepository, character_messages},
        selection::TimelineSelectionRepository,
        storage::SqliteTimelineRepository,
    };

    struct Stage(std::path::PathBuf);
    impl Drop for Stage {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn stage(
        source: &InspectedPythonArchive,
        branch: &str,
    ) -> (Stage, SqliteTimelineRepository, Value) {
        let stage = Stage(std::env::temp_dir().join(format!("cartridges-{}", Uuid::new_v4())));
        std::fs::create_dir(&stage.0).unwrap();
        let bound = source.bind_canonical_memory(&TimelineStore::new()).unwrap();
        let report = bound
            .stage_canonical_profile_with_extras(&stage.0, Some(branch), &[])
            .unwrap();
        let repo = SqliteTimelineRepository::open(stage.0.join("timeline.sqlite3")).unwrap();
        assert!(source.check_sqlite(&repo, &bound.observers).unwrap().1);
        assert!(source.bind_sqlite(&repo, &bound.observers).is_err());
        (stage, repo, report)
    }

    #[test]
    fn full_audit_survives_the_bounded_private_game_history() {
        let events = (1..=259)
            .map(|n| {
                if n <= 227 {
                    message(n, "Player", &["Kind", CART])
                } else if n <= 230 {
                    message(n, "Player", &[CART])
                } else {
                    let mut reply = message(n, CART, &[CART]);
                    reply.links.push(("reply_to".into(), "e230".into()));
                    reply
                }
            })
            .collect();
        let source = inspect(events);
        let (_stage, repo, report) = stage(&source, "main");
        assert_eq!(report["cartridge_shared_events"], 227);
        assert_eq!(report["cartridge_only_events"], 32);
        assert_eq!(report["cartridge_replies"], 29);
        let selected = repo.selection().unwrap().unwrap();
        let world = repo.world(selected.branch_id).unwrap();
        assert_eq!(world.len(), 259);
        assert!(
            world[227..]
                .iter()
                .all(|fact| fact.draft.observers.is_empty())
        );
        for id in CharacterId::ALL {
            let visible = character_messages(&world, id);
            assert_eq!(visible.len(), if id == CharacterId::Kind { 227 } else { 0 });
            assert!(visible.iter().all(|message| message.sequence <= 227));
        }
        let histories = repo.cartridge_histories(selected).unwrap();
        let lines = histories[CART].as_array().unwrap();
        assert_eq!(lines.len(), 40);
        assert_eq!(lines[0], json!({"role":"user","content":"line 220"}));
        assert_eq!(lines[39], json!({"role":"assistant","content":"line 259"}));
        let branches = repo.archive_snapshot().unwrap().persisted_branches();
        let receipts = &branches[0].receipts;
        assert_eq!(receipts.len(), 259);
        let command = &receipts["e259"].command;
        assert_eq!(command["source"], "fixture");
        assert_eq!(
            command["python_cartridge_events"][0]["links"],
            json!([["reply_to", "e230"]])
        );
        assert_eq!(
            receipts["e1"].command["python_cartridge_events"][0]["observers"],
            json!(["Kind", CART])
        );
    }

    #[test]
    fn disclosure_and_edits_change_only_the_addressed_cartridge() {
        let other = "Cart_portal";
        let disclosure = |n| PythonEvent {
            kind: "EventObserved".into(),
            actor_id: None,
            payload: json!({}),
            links: vec![("observes".into(), "e1".into())],
            ..message(n, "Player", &[other])
        };
        let hide = PythonEvent {
            kind: "MessageHidden".into(),
            actor_id: None,
            payload: json!({"event_ids":["e1"]}),
            ..message(5, "Player", &[CART])
        };
        let source = inspect(vec![
            message(1, CART, &[CART]),
            message(2, "Player", &["Crazy", other]),
            disclosure(3),
            disclosure(4),
            hide,
            message(6, CART, &[CART]),
        ]);
        let (_stage, repo, _) = stage(&source, "main");
        let selected = repo.selection().unwrap().unwrap();
        let histories = repo.cartridge_histories(selected).unwrap();
        assert_eq!(
            histories[CART],
            json!([{"role":"assistant","content":"line 6"}])
        );
        assert_eq!(
            histories[other],
            json!([
                {"role":"user","content":"line 2"},
                {"role":"user","content":"line 1"}
            ])
        );
        let world = repo.world(selected.branch_id).unwrap();
        let visible = character_messages(&world, CharacterId::Crazy);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].sequence, 2);
        assert_eq!(world[2].draft.links[0].event_id, world[0].draft.id);
    }

    #[test]
    fn checkpoint_and_fork_use_their_own_visibility_cutoff() {
        let control = |n, kind: &str, payload: Value, audience: &[&str]| PythonEvent {
            kind: kind.into(),
            payload,
            actor_id: None,
            ..message(n, "Player", audience)
        };
        let checkpoint = control(2, "Checkpoint", json!({"snapshot":{}}), &[]);
        let reset = control(3, "CharacterContextReset", json!({}), &[CART]);
        let mut fork = control(3, "BranchCreated", json!({"checkpoint_id":"e2"}), &[]);
        fork.event_id = "fork".into();
        fork.branch_id = "child".into();
        fork.links.push(("caused_by".into(), "e2".into()));
        let mut revision = control(
            4,
            "MessageRevised",
            json!({"event_id":"e1","message":{"content":"edited"}}),
            &[CART],
        );
        revision.branch_id = "child".into();
        let source = inspect(vec![
            message(1, "Player", &[CART]),
            checkpoint,
            reset,
            fork,
            revision,
        ]);
        let (stage, repo, _) = stage(&source, "child");
        let selected = repo.selection().unwrap().unwrap();
        assert_eq!(
            repo.cartridge_histories(selected).unwrap()[CART][0]["content"],
            "edited"
        );
        let db = rusqlite::Connection::open(stage.0.join("timeline.sqlite3")).unwrap();
        let saved: String = db
            .query_row(
                "SELECT lines_json FROM timeline_unity_cartridges WHERE checkpoint_id=?",
                [mapped("event", "session", "e2").candidate_uuid.to_string()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&saved).unwrap()[0]["content"],
            "line 1"
        );
        let rows: i64 = db
            .query_row(
                "SELECT count(*) FROM timeline_unity_cartridges",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(rows, 2);
    }
}
