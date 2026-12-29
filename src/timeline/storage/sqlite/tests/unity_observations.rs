use super::*;
use crate::{
    identity::CharacterId,
    knowledge::{
        history_generation::render_archived_history_evidence,
        history_retrieval::{search_archived_history, search_history},
        history_window::HistoryWindow,
    },
    timeline::view::MitaView,
};
use serde_json::Value;

const CHANNEL: &str = "unity_observations";

fn fixture() -> (TestDb, SqliteTimelineRepository, SessionId, BranchId) {
    let db = TestDb::new();
    let mut repo = SqliteTimelineRepository::open(&db.0).unwrap();
    let (session, branch) = repo.open_or_create_session().unwrap();
    repo.select_branch(branch, None).unwrap();
    (db, repo, session, branch)
}

fn check_recall(
    repo: &SqliteTimelineRepository,
    branch: BranchId,
    observer: CharacterId,
    query: &str,
) {
    let facts = repo.world(branch).unwrap();
    let view = MitaView::from_facts(branch, facts.last().unwrap().sequence, observer, &facts);
    assert!(view.messages().is_empty());
    let active = HistoryWindow::capture(&view, None, 5);
    assert!(
        search_archived_history(observer, &view, &active, query, Default::default())
            .unwrap()
            .hits
            .is_empty()
    );
    let archived = HistoryWindow::capture(&view, None, 0);
    let mut result =
        search_archived_history(observer, &view, &archived, query, Default::default()).unwrap();
    assert_eq!(result.hits.len(), 1);
    let evidence = render_archived_history_evidence(observer, &view, &archived, &result, 5, 1200)
        .unwrap()
        .unwrap();
    assert!(evidence.contains(query));
    assert_eq!(result.hits[0].metadata["role"], "unity_activity");
    result.hits[0].content.push('!');
    assert!(
        render_archived_history_evidence(observer, &view, &archived, &result, 5, 1200).is_err()
    );
    let stranger = CharacterId::Crazy;
    let private = MitaView::from_facts(branch, view.through, stranger, &facts);
    assert!(private.world_events().is_empty());
    assert!(
        search_history(stranger, &private, query, Default::default())
            .unwrap()
            .hits
            .is_empty()
    );
}

#[test]
fn private_activity_recall_after_restart() {
    let (db, mut repo, session, branch) = fixture();
    let packet = json!({
        "expected_branch_id":branch.0, "session_id":session.0, "operation_id":Uuid::new_v4(),
        "observer_character_id":"Kind", "events":[{
            "event_id":Uuid::new_v4(), "occurred_at_unix_ms":123, "text":"You explored with ShortHair.",
            "activity":{"kind":"outing.completed","location":"InfinityHub","game_day":17,"minute":875,
                "participants":["Kind","ShortHair"],"route":"Floodline"}
        }]
    });
    let mut invalid = packet.clone();
    invalid["events"][0]["activity"]["minute"] = json!(1440);
    assert!(repo.unity_session_command(CHANNEL, invalid).is_err());
    let ack = repo.unity_session_command(CHANNEL, packet.clone()).unwrap();
    drop(repo);
    let mut repo = SqliteTimelineRepository::open(&db.0).unwrap();
    assert_eq!(
        repo.unity_session_command(CHANNEL, packet.clone()).unwrap(),
        ack
    );
    let mut changed = packet.clone();
    changed["events"][0]["activity"]["route"] = json!("Another");
    assert!(repo.unity_session_command(CHANNEL, changed).is_err());
    let facts = repo.world(branch).unwrap();
    assert_eq!(facts.len(), 1);
    let peer = MitaView::from_facts(branch, facts[0].sequence, CharacterId::ShortHair, &facts);
    assert!(peer.world_events().is_empty());
    check_recall(&repo, branch, CharacterId::Kind, "Floodline");
}

fn companion(character: CharacterId) -> crate::relationships::Peer {
    crate::relationships::Peer {
        actor_id: character.to_string(),
        character,
        epoch: None,
    }
}

#[test]
fn shared_exploration_is_personal_and_repeatable_without_duplicating_memory() {
    use crate::timeline::{activity::briefing, character_projection::character_memories_at};
    let (_db, mut repo, session, branch) = fixture();
    let partner = companion(CharacterId::ShortHair);
    let packet = |kind: &str, day, minute| {
        json!({
            "expected_branch_id":branch.0, "session_id":session.0, "operation_id":Uuid::new_v4(),
            "observer_character_id":"Kind", "events":[{
                "event_id":Uuid::new_v4(), "occurred_at_unix_ms":123, "text":"Free text stays out of facts.",
                "activity":{"kind":kind,"location":"InfinityHub","game_day":day,"minute":minute,
                    "participants":["Kind","ShortHair"],"route":"Floodline","plan_id":Uuid::new_v4(),
                    "owner_actor_id":"Kind","peer":partner}
            }]
        })
    };
    let first = packet("outing.completed", 0, 0);
    for (field, invalid) in [
        ("actor_id", json!("Elsewhere")),
        ("epoch", json!(1)),
        ("character", json!("Kind")),
    ] {
        let mut bad = first.clone();
        bad["events"][0]["activity"]["peer"][field] = invalid;
        assert!(repo.unity_session_command(CHANNEL, bad).is_err());
    }
    repo.unity_session_command(CHANNEL, packet("outing.interrupted", 0, 0))
        .unwrap();
    let facts = repo.world(branch).unwrap();
    assert_eq!(facts.len(), 1);
    let receipt = repo.unity_session_command(CHANNEL, first.clone()).unwrap();
    assert_eq!(receipt["event_ids"].as_array().unwrap().len(), 1);
    let mut second = packet("outing.completed", 1, 15);
    second["events"]
        .as_array_mut()
        .unwrap()
        .push(packet("outing.completed", 1, 60)["events"][0].clone());
    repo.unity_session_command(CHANNEL, second).unwrap();
    assert_eq!(repo.unity_session_command(CHANNEL, first).unwrap(), receipt);
    let facts = repo.world(branch).unwrap();
    assert_eq!(facts.len(), 5);
    let memories = character_memories_at(&facts, CharacterId::Kind)
        .unwrap()
        .all();
    assert_eq!(memories.len(), 1);
    assert_eq!(
        memories[0].content,
        "You explored Floodline with ShortHair."
    );
    assert!(
        character_memories_at(&facts, CharacterId::ShortHair)
            .unwrap()
            .all()
            .is_empty()
    );
    let view = MitaView::from_facts(
        branch,
        facts.last().unwrap().sequence,
        CharacterId::Kind,
        &facts,
    );
    let before = briefing(&view, Some((0, 0)), std::slice::from_ref(&partner)).unwrap();
    assert!(before.contains("Today: 00:00") && !before.contains("Yesterday"));
    assert!(before.contains("Shared history with ShortHair: 1 "));
    let next = briefing(&view, Some((1, 59)), &[]).unwrap();
    assert!(next.contains("Today: 00:15") && next.contains("Yesterday: 00:00"));
    assert!(!next.contains("01:00"));
    let now = briefing(&view, Some((1, 60)), &[]).unwrap();
    assert!(now.contains("01:00 explored Floodline with ShortHair (x2"));
    assert!(!now.contains("Shared history"));
    assert!(briefing(&view, None, &[]).is_none());
    assert!(briefing(&view, Some((3, 0)), &[]).is_none());
    let mut different = partner.clone();
    different.actor_id = "another".into();
    assert!(briefing(&view, None, &[different]).is_none());
    assert!(
        briefing(&view, Some((3, 0)), &[partner])
            .unwrap()
            .contains("Shared history with ShortHair: 3 ")
    );
}

#[test]
fn legacy_receipt_survives_rename() {
    let (_db, mut repo, session, branch) = fixture();
    let packet = json!({
        "expected_branch_id":branch.0, "session_id":session.0, "operation_id":Uuid::new_v4(),
        "observer_character_id":"Kind", "events":[{
            "event_id":Uuid::new_v4(), "occurred_at_unix_ms":123, "text":"You opened a door."
        }]
    });
    let ack = repo
        .unity_session_command("sandbox_observations", packet.clone())
        .unwrap();
    assert_eq!(repo.unity_session_command(CHANNEL, packet).unwrap(), ack);
    assert_eq!(repo.world(branch).unwrap().len(), 1);
}

#[test]
#[ignore = "Run with the UnityPlayground life profile"]
fn playground_journal_roundtrip() {
    let (db, mut repo, session, branch) = fixture();
    let journal = std::env::var("NEUROMITA_LIFE_JOURNAL").unwrap();
    let run = |action: &str| {
        let output = std::process::Command::new(std::env::var_os("NEUROMITA_LIFE_DOTNET").unwrap())
            .arg(std::env::var_os("NEUROMITA_LIFE_DLL").unwrap())
            .args([
                action,
                &journal,
                &branch.0.simple().to_string(),
                &session.0.simple().to_string(),
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let mut request = run("observations-new");
    for i in 0..2 {
        assert_eq!(request["command"], CHANNEL);
        let receipt = repo
            .unity_session_command(CHANNEL, request.clone())
            .unwrap();
        drop(repo);
        repo = SqliteTimelineRepository::open(&db.0).unwrap();
        let retry = run("observations-retry");
        assert_eq!(retry, request);
        assert_eq!(repo.unity_session_command(CHANNEL, retry).unwrap(), receipt);
        std::fs::write(
            std::path::Path::new(&journal).join("receipt.json"),
            receipt.to_string(),
        )
        .unwrap();
        request = run("observations-ack");
        assert_eq!(repo.world(branch).unwrap().len(), 2 * (i + 1));
    }
    assert!(request.is_null());
    use crate::timeline::{activity::briefing, character_projection::character_memories_at};
    let facts = repo.world(branch).unwrap();
    let through = facts.last().unwrap().sequence;
    for (id, other) in [
        (CharacterId::Kind, CharacterId::ShortHair),
        (CharacterId::ShortHair, CharacterId::Kind),
    ] {
        check_recall(&repo, branch, id, "Floodline");
        let view = MitaView::from_facts(branch, through, id, &facts);
        let book = character_memories_at(&facts, id).unwrap().all();
        assert_eq!(book.len(), 1);
        assert!(matches!(book[0].kind, crate::memory::MemoryKind::RagOnly));
        assert_eq!(
            book[0].content,
            format!("You explored Floodline with {other}.")
        );
        let summary = briefing(&view, Some((18, 10)), &[companion(other)]).unwrap();
        assert!(summary.contains(&format!("Yesterday: 14:35 explored Floodline with {other}")));
        assert!(summary.contains(&format!("Shared history with {other}: 1 ")));
        eprintln!("{id}: one private RagOnly fact, one completed outing with {other} yesterday");
    }
    let stranger = CharacterId::Crazy;
    let private = MitaView::from_facts(branch, through, stranger, &facts);
    assert!(
        character_memories_at(&facts, stranger)
            .unwrap()
            .all()
            .is_empty()
    );
    assert!(briefing(&private, Some((18, 10)), &[companion(CharacterId::Kind)]).is_none());
}
