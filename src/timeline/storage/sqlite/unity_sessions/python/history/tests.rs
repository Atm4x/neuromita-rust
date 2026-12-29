use super::*;
use crate::timeline::{
    domain::{EventDraft, TimelineRepository},
    selection::TimelineSelectionRepository,
    storage::assets::{DESKTOP_ASSET_LIMIT, TimelineAssetStore},
};
use serde_json::json;
use std::path::PathBuf;
use uuid::Uuid;

struct Stage(PathBuf);
impl Stage {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("hc-history-{}", Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        let stage = Self(path);
        stage.sql("
            CREATE TABLE timeline_unity_hardcore(session_id TEXT, ended_event_id TEXT);
            CREATE TABLE timeline_unity_actor_memory(
                session_id TEXT, actor_id TEXT, template_id TEXT, epoch INTEGER, pending_death_id TEXT);
            CREATE TABLE timeline_unity_actor_deaths(
                session_id TEXT, actor_id TEXT, death_id TEXT, previous_epoch INTEGER, reset_event_id TEXT);
            INSERT INTO timeline_unity_hardcore VALUES ('run',NULL),('empty','end-empty');
            INSERT INTO timeline_unity_actor_memory VALUES
                ('run','a','Kind',1,NULL),('run','b','Crazy',0,NULL);
            INSERT INTO timeline_unity_actor_deaths VALUES
                ('run','a','00000000000000000000000000000001',0,'e2');");
        stage
    }

    fn sql(&self, sql: &str) {
        Connection::open(&self.0.join("world.db"))
            .unwrap()
            .exec(sql)
            .unwrap();
    }

    fn prepare(&self, source: &InspectedPythonArchive) -> Result<Option<PythonHardcoreImport>> {
        SqliteTimelineRepository::prepare_python_hardcore(source, &self.0.join("world.db"))
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn owner(session: &str, actor: &str, epoch: u64) -> String {
    let actor = Actor {
        actor_id: actor.into(),
        template_id: "Kind".into(),
        epoch,
    };
    format!("{}{epoch}", actor.owner_prefix(session).unwrap())
}

fn archive(session: &str, keys: &[&str]) -> InspectedPythonArchive {
    let mut events = Vec::new();
    let mut operations = Vec::new();
    for (i, key) in keys.iter().enumerate() {
        let sequence = i + 1;
        let event_id = format!("e{sequence}");
        let mut operation = event_id.clone();
        let (kind, actor, observers, payload) = if key.is_empty() {
            (
                "Checkpoint",
                Value::Null,
                json!([]),
                json!({"snapshot":{}, "label":"test"}),
            )
        } else if sequence.is_multiple_of(2) {
            operation = format!("ironman-death:{:032x}", sequence / 2);
            (
                "CharacterContextReset",
                Value::Null,
                json!([key]),
                json!({}),
            )
        } else {
            (
                "CharacterMessage",
                json!(key),
                json!([key]),
                json!({"content":event_id}),
            )
        };
        let mut event = json!({
            "event_id":event_id, "kind":kind, "actor_id":actor, "observers":observers,
            "payload":payload, "schema_version":1, "links":[]
        });
        operations.push(json!({
            "branch_id":"root", "key":operation, "event_ids":[event_id],
            "intent":{"command":{}, "events":[event]}
        }));
        event["session_id"] = json!(session);
        event["branch_id"] = json!("root");
        event["sequence"] = json!(sequence);
        event["occurred_at"] = json!("2026-01-01T00:00:00.123456Z");
        events.push(event);
    }
    let raw = json!({
        "archive_version":1, "session_id":session, "root_branch_id":"root",
        "branches":[{"branch_id":"root","session_id":session,"parent_branch_id":null,
                     "fork_sequence":0, "head_sequence":events.len(),"checkpoint_id":null}],
        "events":events,"operations":operations
    });
    inspect_python_archive(&serde_json::to_vec(&raw).unwrap()).unwrap()
}

#[test]
fn restores_history_after_knowledge_and_keeps_sandbox_separate_on_reopen() {
    let stage = Stage::new();
    let old = owner("run", "a", 0);
    let new = owner("run", "a", 1);
    let other = owner("run", "b", 0);
    let source = archive("run", &[&old, &old, &new]);
    let plan = stage.prepare(&source).unwrap().unwrap();
    assert_eq!(
        plan.bindings,
        BTreeMap::from([(old.clone(), CharacterId::Kind)])
    );
    assert!(!plan.owners[&old].current);
    assert!(plan.owners[&new].current);
    assert_eq!(plan.owners[&new].epoch, 1);
    assert_eq!(plan.owners[&new].session_id, plan.session);
    assert_eq!(plan.owners[&other].template, CharacterId::Crazy);
    assert_eq!(plan.archive.event_times, source.event_times);
    let empty = stage
        .prepare(&archive("empty", &["", ""]))
        .unwrap()
        .unwrap();
    assert!(empty.owners.is_empty());
    assert!(stage.prepare(&archive("sandbox", &[""])).unwrap().is_none());

    let path = stage.0.join("timeline.sqlite3");
    let assets = TimelineAssetStore::new(stage.0.join("assets"), DESKTOP_ASSET_LIMIT).unwrap();
    let mut repo = SqliteTimelineRepository::open(&path).unwrap();
    let (_, sandbox) = repo.open_or_create_session().unwrap();
    let plans = [&plan, &empty];
    for run in plans {
        run.archive
            .bind_memory(&TimelineStore::new(), &run.bindings)
            .unwrap()
            .import_sqlite(&mut repo, &assets)
            .unwrap();
    }
    let original = repo.select_branch(plan.branch, None).unwrap();
    let mut change = EventDraft::new(EventKind::CharacterVariablesChanged);
    change.actor = Some("Kind".into());
    change.observers.insert(CharacterId::Kind);
    change.payload.insert("variables".into(), json!({"note":1}));
    repo.append(plan.branch, 3, "knowledge", json!({}), vec![change])
        .unwrap();
    let facts = repo.world(plan.branch).unwrap();
    assert!(
        repo.register_python_hardcore(&plans, empty.branch, plan.branch)
            .is_err()
    );
    assert_eq!(repo.selection().unwrap(), Some(original));
    assert!(!repo.hardcore_selected(original).unwrap());
    let selected = repo
        .register_python_hardcore(&plans, sandbox, plan.branch)
        .unwrap();
    drop(repo);

    let mut repo = SqliteTimelineRepository::open(path).unwrap();
    assert_eq!(repo.world(plan.branch).unwrap(), facts);
    assert_eq!(selected.branch_id, plan.branch);
    assert!(repo.hardcore_selected(selected).unwrap());
    assert_eq!(
        repo.sandbox_repository()
            .unwrap()
            .selection()
            .unwrap()
            .unwrap()
            .branch_id,
        sandbox
    );
    assert!(repo.select_branch(empty.branch, Some(selected)).is_err());
    assert_eq!(
        repo.context_epoch(plan.branch, CharacterId::Kind).unwrap(),
        2
    );
    assert!(
        !repo
            .knows(plan.branch, CharacterId::Kind, facts[0].draft.id, None)
            .unwrap()
    );
    assert!(
        repo.knows(plan.branch, CharacterId::Kind, facts[2].draft.id, None)
            .unwrap()
    );
    assert!(
        !repo
            .knows(plan.branch, CharacterId::Crazy, facts[2].draft.id, None)
            .unwrap()
    );
    let db = repo.connection().unwrap();
    for run in plans {
        assert!(
            hardcore_run(&db, run.session)
                .unwrap()
                .unwrap()
                .ended
                .is_some()
        );
        memory::validate(&db, run.session, run.branch).unwrap();
    }
    let actors = instances::validated_bindings(&db, plan.session).unwrap();
    assert_eq!(actors.iter().find(|a| a.actor == "a").unwrap().epoch, 1);
}

#[test]
fn all_six_retired_keys_survive_projection_and_only_the_latest_is_current() {
    let stage = Stage::new();
    stage.sql("UPDATE timeline_unity_actor_memory SET epoch=6 WHERE actor_id='a'");
    for death in 2..=6 {
        stage.sql(&format!(
            "INSERT INTO timeline_unity_actor_deaths VALUES ('run','a','{death:032x}',{},'e{}')",
            death - 1,
            death * 2
        ));
    }
    let keys = (0..=6)
        .map(|epoch| owner("run", "a", epoch))
        .collect::<Vec<_>>();
    let events = (0..13).map(|i| keys[i / 2].as_str()).collect::<Vec<_>>();
    let source = archive("run", &events);
    let plan = stage.prepare(&source).unwrap().unwrap();
    assert_eq!(plan.resets.len(), 6);
    assert_eq!(plan.bindings.len(), 1);
    for (epoch, key) in keys.iter().enumerate() {
        assert_eq!(plan.owners[key].epoch, epoch as u64);
        assert_eq!(plan.owners[key].current, epoch == 6);
    }
    let canonical = plan
        .archive
        .bind_memory(&TimelineStore::new(), &plan.bindings)
        .unwrap()
        .prepare_canonical()
        .unwrap();
    assert_eq!(canonical.receipt_count(), events.len());
}

#[test]
fn rejects_stale_foreign_pending_and_ambiguous_owners() {
    let stage = Stage::new();
    let old = owner("run", "a", 0);
    let new = owner("run", "a", 1);
    let foreign = owner("empty", "a", 1);
    for keys in [
        [&old, &old, &old],
        [&new, &old, &new],
        [&old, &old, &foreign],
    ] {
        assert!(
            stage
                .prepare(&archive("run", &keys.map(String::as_str)))
                .is_err()
        );
    }
    let source = archive("run", &[&old, &old]);
    assert!(stage.prepare(&source).unwrap().unwrap().owners[&new].current);
    stage.sql("UPDATE timeline_unity_actor_memory SET template_id='Kind' WHERE actor_id='b'");
    assert!(stage.prepare(&source).is_err());
    stage.sql(
        "DELETE FROM timeline_unity_actor_memory WHERE actor_id='b';
               UPDATE timeline_unity_actor_memory SET pending_death_id='pending'",
    );
    assert!(stage.prepare(&source).is_err());
    stage.sql(
        "UPDATE timeline_unity_actor_memory SET pending_death_id=NULL;
               UPDATE timeline_unity_actor_deaths SET reset_event_id='e1'",
    );
    assert!(stage.prepare(&source).is_err());
    stage.sql("DELETE FROM timeline_unity_actor_deaths");
    assert!(stage.prepare(&source).is_err());
}
