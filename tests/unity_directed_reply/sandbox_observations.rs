use super::{Database, TEST_LOCK, current_branch, receive_unity, uid};
use crate::local_gemini_payload;
use serde_json::json;
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unity_observations_replay_once_and_reach_only_the_observers_prompt() {
    let _lock = TEST_LOCK.lock().await;
    let db = Database::new();
    let mut game = db.start().await;
    let catalog = game.ok("catalog", json!({})).await;
    assert_eq!(catalog["sandbox_observations_version"], 1);
    assert_eq!(catalog["unity_observations_version"], 1);
    assert_eq!(catalog["unity_activity_actors_version"], 1);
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
    let cmd = "unity_observations";
    let mut kind = batch("Kind", &["MapleMarker", "CedarMarker"]);
    kind["events"][0]["activity"] = json!({
        "kind":"outing.completed", "location":"InfinityHub", "game_day":17, "minute":875,
        "participants":["Kind","ShortHair"], "route":"Floodline"
    });
    kind["events"][1]["activity"] = json!({
        "kind":"journey.arrived", "location":"KindHouse", "game_day":18, "minute":1439,
        "participants":["Kind"]
    });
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
    game.ok("sandbox_observations", crazy).await;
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
            "character":who,"participants":[who],"data":{"message":"What happened?"},"context":{"game_day":19,"game_minute":0}
        });
        let (id, call) = game.begin(&request).await;
        let payload = local_gemini_payload(call.context).await;
        let history = payload["contents"].to_string();
        let wire = payload.to_string();
        assert!(!wire.contains("RejectedMarker"));
        assert_eq!(
            wire.contains("[PERSONAL ACTIVITY HISTORY]"),
            who == "Kind",
            "{who}"
        );
        assert_eq!(
            wire.contains("Yesterday: 23:59 arrived at KindHouse"),
            who == "Kind"
        );
        for (marker, owner) in [
            ("MapleMarker", "Kind"),
            ("Floodline", "Kind"),
            ("day 17 14:35", "Kind"),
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unity_observations_recall_a_shared_outing_only_with_the_matching_nearby_actor() {
    let _lock = TEST_LOCK.lock().await;
    let db = Database::new();
    let mut game = db.start_with_profile(true, Some("Personal")).await;
    let catalog = game.ok("catalog", json!({})).await;
    let branch = current_branch(&catalog, &catalog["active_branch_id"]);
    let peer = |id: &str| json!({"actor_id":id, "character":"ShortHair", "epoch":null});
    let packet = json!({
        "operation_id":uid(), "expected_branch_id":branch["branch_id"],
        "session_id":branch["session_id"], "observer_character_id":"Kind",
        "events":[{"event_id":uid(),"occurred_at_unix_ms":123,"text":"You returned home.",
            "activity":{"kind":"outing.completed","location":"InfinityHub","game_day":1,"minute":60,
                "participants":["kind-1","short-1"],"route":"Drift","plan_id":uid(),
                "owner_actor_id":"kind-1","peer":peer("short-1")}
        }]
    });
    game.ok("unity_observations", packet).await;
    for id in ["short-1", "short-2"] {
        let request = json!({
            "action":"create_task","req_id":uid(),"type":"answer","sender":"Player",
            "character":"Kind","participants":["Kind"],"data":{"message":"Do you know her?"},
            "context":{"game_day":8,"game_minute":0,"relationship_version":1,
                "relationship_session":branch["session_id"],"relationship_branch":branch["branch_id"],
                "relationship_social":{"nearby":[peer(id)],"controlled":false}}
        });
        let (task, call) = game.begin(&request).await;
        let wire = local_gemini_payload(call.context).await.to_string();
        assert_eq!(
            wire.contains("Shared history with ShortHair: 1 completed outing together."),
            id == "short-1"
        );
        assert!(!wire.contains("Today: 01:00"));
        call.reply.send(Arc::from("No thanks")).unwrap();
        let reply = receive_unity(&mut game.read, "task_update", true).await;
        assert_eq!(reply["uid"], task);
        assert_eq!(reply["status"], "SUCCESS");
    }
    game.stop().await;
}
