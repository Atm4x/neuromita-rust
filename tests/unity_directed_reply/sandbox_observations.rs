use super::{Database, TEST_LOCK, current_branch, receive_unity, uid};
use crate::local_gemini_payload;
use serde_json::json;
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sandbox_observations_replay_once_and_reach_only_the_observers_prompt() {
    let _lock = TEST_LOCK.lock().await;
    let db = Database::new();
    let mut game = db.start().await;
    let catalog = game.ok("catalog", json!({})).await;
    assert_eq!(catalog["sandbox_observations_version"], 1);
    let branch = current_branch(&catalog, &catalog["active_branch_id"]);
    let batch = |observer: &str, texts: &[&str]| {
        let events: Vec<_> = texts
            .iter()
            .enumerate()
            .map(|(i, text)| json!({"event_id":uid(),"occurred_at_unix_ms":123+i,"text":text}))
            .collect();
        json!({
            "operation_id":uid(), "expected_branch_id":branch["branch_id"],
            "session_id":branch["session_id"], "observer_character_id":observer, "events":events
        })
    };
    let cmd = "sandbox_observations";
    let kind = batch("Kind", &["MapleMarker", "CedarMarker"]);
    let crazy = batch("Crazy", &["OakMarker"]);
    game.reject(
        cmd,
        batch("Kind", &["RejectedMarker", "[GAME_MASTER] task"]),
    )
    .await;
    let receipt = game.ok(cmd, kind.clone()).await;
    assert_eq!(
        receipt["event_ids"],
        json!([kind["events"][0]["event_id"], kind["events"][1]["event_id"]])
    );
    game.ok(cmd, crazy).await;
    game.stop().await;

    let mut game = db.start().await;
    assert_eq!(game.ok(cmd, kind).await, receipt);
    let after = game.ok("catalog", json!({})).await;
    assert_eq!(
        current_branch(&after, &branch["branch_id"])["head_sequence"],
        branch["head_sequence"].as_u64().unwrap() + 3
    );
    for who in ["Kind", "Crazy"] {
        let request = json!({
            "action":"create_task","req_id":uid(),"type":"answer","sender":"Player",
            "character":who,"participants":[who],"data":{"message":"What happened?"},"context":{}
        });
        let (id, call) = game.begin(&request).await;
        let payload = local_gemini_payload(call.context).await;
        let history = payload["contents"].to_string();
        let wire = payload.to_string();
        assert!(!wire.contains("RejectedMarker"));
        for (marker, owner) in [
            ("MapleMarker", "Kind"),
            ("CedarMarker", "Kind"),
            ("OakMarker", "Crazy"),
        ] {
            let expected = usize::from(who == owner);
            assert_eq!(history.matches(marker).count(), expected, "{who} {marker}");
            assert_eq!(wire.matches(marker).count(), expected, "{who} {marker}");
        }
        call.reply.send(Arc::from("I remember.")).unwrap();
        let reply = receive_unity(&mut game.read, "task_update", true).await;
        assert_eq!(reply["uid"], id);
        assert_eq!(reply["status"], "SUCCESS");
    }
    game.stop().await;
}
