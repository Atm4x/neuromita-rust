use super::{Database, Game, TEST_LOCK, binding, receive_unity, uid};
use neuromita::{
    app::ApplicationLifecycle,
    game_link::GameLinkConfig,
    generation::{
        GenerationPreset, PresetCatalog, ProviderTemplate,
        gemini::{GeminiProvider, GeminiRequestOptions, GeminiTemplate, GenerationSettings},
    },
    timeline::TimelineConfig,
};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    sync::mpsc,
    time::timeout,
};
use uuid::Uuid;

const WAIT: Duration = Duration::from_secs(10);
#[derive(Clone, Copy)]
struct Ask {
    action: &'static str,
    lap: Option<(&'static str, &'static str)>,
}
impl Ask {
    fn reason(self) -> String {
        format!("The player requests permission for {}.", self.action)
    }
    fn text(self) -> String {
        let mut text = format!("[PlayerInteractionRequest] {}", self.reason());
        if let Some((_, detail)) = self.lap {
            text.push(' ');
            text.push_str(detail);
        }
        text
    }
}
const WALK: Ask = Ask {
    action: "walk_hand_mita",
    lap: None,
};
const ANSWER: &str = "Да, я согласна вести тебя за руку.";

fn uuid(value: &Value) -> Uuid {
    Uuid::parse_str(value.as_str().unwrap()).unwrap()
}

async fn start(db: &Database, http: &TcpListener) -> Game {
    let template = GeminiTemplate::new(
        &format!("http://{}/", http.local_addr().unwrap()),
        "test-model",
        "fixture",
        GenerationSettings::new(0.0, 512, WAIT).unwrap(),
    )
    .unwrap()
    .with_options(GeminiRequestOptions {
        max_retries: 0,
        ..Default::default()
    })
    .unwrap();
    let mut cfg = super::super::config_with_provider(Arc::new(GeminiProvider::new().unwrap()));
    cfg.presets = PresetCatalog::single(GenerationPreset::new(ProviderTemplate::Gemini(template)));
    let kind = super::super::CharacterId::Kind;
    let mut profile = cfg.presets.observe().borrow().assignments.profile(kind);
    profile.prompt_set = Some("Personal".into());
    cfg.presets.save_profile(kind, None, profile).unwrap();
    cfg.prompts = Some(Arc::new(neuromita::prompts::PromptCatalog::new(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Prompts"),
    )));
    cfg.game_link = Some(GameLinkConfig::new("127.0.0.1:0".parse().unwrap()));
    cfg.timeline = TimelineConfig::Persistent {
        database: db.path(),
    };
    let app = ApplicationLifecycle::start(cfg).await.unwrap();
    Game::connect(app, mpsc::unbounded_channel().1).await
}

// Serve exactly one real HTTP exchange per admitted GameLink attempt.
async fn respond(http: &TcpListener, grant: bool, case: Ask) {
    let (stream, _) = http.accept().await.unwrap();
    let mut stream = BufReader::new(stream);
    let mut length = None;
    loop {
        let mut line = String::new();
        assert_ne!(stream.read_line(&mut line).await.unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = Some(value.trim().parse::<usize>().unwrap());
        }
    }
    let mut bytes = vec![0; length.expect("provider request length")];
    stream.read_exact(&mut bytes).await.unwrap();
    let request: Value = serde_json::from_slice(&bytes).unwrap();
    let prompt = request.to_string();
    if let Some((_, detail)) = case.lap {
        assert!(prompt.contains(detail), "missing lap direction");
    }
    assert!(
        prompt.contains(&case.reason()),
        "private cause missing from prompt"
    );
    assert!(!prompt.contains("May I? “") && !prompt.contains("Можно? «"));

    let (status, body) = if grant {
        let reply = json!({
            "segments":[{"text":ANSWER}],
            "state_update":{"relationships":{"player":{"permissions":{(case.action):"once"}}}}
        });
        let result = json!({"candidates":[{
            "content":{"role":"model","parts":[{"text":reply.to_string()}]},
            "finishReason":"STOP"
        }]});
        ("200 OK", result)
    } else {
        (
            "503 Service Unavailable",
            json!({"error":{"message":"fixture"}}),
        )
    };
    let body = body.to_string();
    let wire = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(wire.as_bytes()).await.unwrap();
}

async fn bind(game: &mut Game, run: &Value, actor: &str) -> Value {
    let bound = game.ok("hardcore_actor_bind", binding(run, actor)).await;
    assert_eq!(bound["actor_id"], actor);
    assert_eq!(bound["template_id"], "Kind");
    assert_eq!(bound["epoch"], 0);
    for key in ["session_id", "branch_id"] {
        assert_eq!(bound[key], run[format!("target_{key}")]);
        assert_eq!(bound[key], uuid(&bound[key]).simple().to_string());
    }
    json!({
        "session_id":bound["session_id"],"branch_id":bound["branch_id"],
        "actor_instance_id":bound["actor_id"],"character_id":bound["template_id"],"epoch":bound["epoch"]
    })
}

fn ask(stamp: &Value, case: Ask) -> Value {
    let actor = &stamp["actor_instance_id"];
    let mut packet = json!({
        "action":"create_task","type":"react","sender":"Player","req_id":uid(),
        "character":"Kind","participants":[],
        "data":{"reason_type":"PlayerInteractionRequest","reason_content":case.reason(),
            "observer_character_id":"Kind","react_level":"Answer","relationship_ask":case.action},
        "context":{
            "relationship_version":1,"relationship_hardcore_version":1,
            "relationship_mode":1,"relationship_time_ms":1250,
            "relationship_session":uuid(&stamp["session_id"]).to_string(),
            "relationship_branch":uuid(&stamp["branch_id"]).to_string(),
            "relationship_social":{"nearby":[],"controlled":false,"ask":case.action,"mood":null},
            "hardcore_actor_memory":stamp,"exact_gameplay_context":"KindHouse",
            "dialogue":{"speaker_actor_id":"Player","responder_actor_id":actor,
                "participants":[{"actor_id":actor,"character_id":"Kind"}]}
        }
    });
    if let Some((role, _)) = case.lap {
        packet["data"]["lap_rest_role"] = json!(role);
    }
    packet
}

async fn access(game: &mut Game, stamp: &Value) -> Value {
    let fields = json!({
        "session":stamp["session_id"],"branch":stamp["branch_id"],"character":"Kind",
        "hardcore_actor_memory":stamp,"relationship_time_ms":1250
    });
    let body = game.ok("player_access", fields).await;
    let value = &body["player_access"];
    assert_eq!(value["version"], 1);
    assert_eq!(uuid(&value["session"]), uuid(&stamp["session_id"]));
    assert_eq!(uuid(&value["branch"]), uuid(&stamp["branch_id"]));
    // Check spelling at delivery, after exercising journal admission even on older servers.
    let scope = &value["hardcore_actor_memory"];
    for key in ["session_id", "branch_id"] {
        assert_eq!(uuid(&scope[key]), uuid(&stamp[key]));
    }
    for key in ["actor_instance_id", "character_id", "epoch"] {
        assert_eq!(scope[key], stamp[key]);
    }
    assert_eq!(value["carry"], "ask");
    assert!(value.get("timed").is_none());
    value.clone()
}

// Primary writes branch facts. A sibling of the same template owns a separate receipt chain.
fn journal(db: &Database, stamp: &Value, owner: &Value, primary: bool) -> Vec<Value> {
    let conn = db.sql();
    let owner = uuid(owner).to_string();
    let session = uuid(&stamp["session_id"]).to_string();
    let (role, head): (String, i64) = conn
        .query_row(
            "SELECT t.role,h.private_head FROM timeline_unity_hardcore_actors h
             JOIN timeline_actors t ON t.actor_id=h.owner_id AND t.session_id=h.session_id
               AND t.template=h.template_id
             WHERE h.owner_id=? AND h.session_id=? AND h.actor_id=? AND h.epoch=0",
            rusqlite::params![owner, session, stamp["actor_instance_id"].as_str().unwrap()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    let mut drafts = Vec::new();
    if primary {
        assert_eq!(role, "primary");
        assert_eq!(head, 0);
        let branch = uuid(&stamp["branch_id"]).to_string();
        let mut query = conn
            .prepare(
                "SELECT sequence,fact_json FROM timeline_events
                 WHERE branch_id=? ORDER BY sequence",
            )
            .unwrap();
        let mut rows = query.query([&branch]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            let fact: Value = serde_json::from_str(&row.get::<_, String>(1).unwrap()).unwrap();
            let draft = &fact["draft"];
            if draft["payload"].get("relationship_ask").is_some() {
                let audience: String = conn
                    .query_row(
                        "SELECT group_concat(character_id) FROM timeline_observers
                         WHERE branch_id=? AND sequence=?",
                        rusqlite::params![branch, row.get::<_, i64>(0).unwrap()],
                        |row| row.get(0),
                    )
                    .unwrap();
                assert_eq!(audience, "Kind");
            }
            drafts.push(draft.clone());
        }
    } else {
        assert_eq!(role, "instance");
        let mut query = conn
            .prepare(
                "SELECT first_sequence,receipt_json FROM timeline_unity_actor_receipts
                 WHERE owner_id=? ORDER BY first_sequence",
            )
            .unwrap();
        let mut rows = query.query([&owner]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            assert_eq!(
                row.get::<_, i64>(0).unwrap(),
                i64::try_from(drafts.len() + 1).unwrap()
            );
            let receipt: Value = serde_json::from_str(&row.get::<_, String>(1).unwrap()).unwrap();
            drafts.extend_from_slice(receipt["drafts"].as_array().unwrap());
        }
        assert_eq!(i64::try_from(drafts.len()).unwrap(), head);
    }
    drafts
}

fn verify(drafts: &[Value], cause: Uuid, message: Option<Uuid>, case: Ask) {
    let events = |kind: &str| {
        drafts
            .iter()
            .filter(|d| d["kind"] == kind)
            .collect::<Vec<_>>()
    };
    assert!(events("PlayerMessage").is_empty());
    let asks = events("UnityEvent");
    assert_eq!(asks.len(), 1);
    let ask = asks[0];
    assert_eq!(uuid(&ask["id"]), cause);
    assert!(ask["actor"].is_null());
    assert_eq!(ask["observers"], json!(["Kind"]));
    assert_eq!(ask["links"], json!([]));
    let mut payload = json!({"relationship_ask":case.action,"text":case.text()});
    if let Some((role, _)) = case.lap {
        payload["lap_rest_role"] = json!(role);
    }
    assert_eq!(ask["payload"], payload);
    let replies = events("CharacterMessage");
    let changes = events("CharacterRelationshipChanged");
    let Some(message) = message else {
        assert!(replies.is_empty() && changes.is_empty());
        return;
    };
    assert_eq!(replies.len(), 1);
    assert_eq!(changes.len(), 1);
    let reply = replies[0];
    let change = changes[0];
    assert_eq!(uuid(&reply["id"]), message);
    assert!(reply["payload"]["content"].to_string().contains(ANSWER));
    for (event, relation, id) in [(reply, "react_to", cause), (change, "caused_by", message)] {
        assert_eq!(event["actor"], "Kind");
        assert_eq!(event["observers"], json!(["Kind"]));
        assert!(
            event["links"]
                .as_array()
                .unwrap()
                .iter()
                .any(|link| { link["relation"] == relation && uuid(&link["event_id"]) == id })
        );
    }
    let patch = &change["payload"]["relationship"];
    assert_eq!(uuid(&patch["cause"]), cause);
    assert_eq!(
        patch["player"]["permissions"],
        json!({(case.action):"once"})
    );
}

async fn attempt(
    game: &mut Game,
    http: &TcpListener,
    packet: &Value,
    stamp: &Value,
    case: Ask,
) -> Value {
    let retry = packet.get("failed");
    game.send(packet.clone()).await;
    let pending = receive_unity(&mut game.read, "task_update", false).await;
    assert_eq!(pending["status"], "PENDING", "{pending}");
    timeout(WAIT, respond(http, retry.is_some(), case))
        .await
        .expect("missing HTTP request");
    let done = tokio::select! {
        biased;
        _ = http.accept() => panic!("unexpected automatic provider retry"),
        frame = receive_unity(&mut game.read, "task_update", true) => frame,
    };
    assert_eq!(pending["uid"], done["uid"]);
    for frame in [&pending, &done] {
        let body = &frame["body"];
        let data = &body["data"];
        assert_eq!(body["uid"], frame["uid"]);
        assert_eq!(body["status"], frame["status"]);
        assert_eq!(body["type"], "react");
        assert_eq!(data["req_id"], packet["req_id"]);
        assert_eq!(data["event_type"], "react");
        assert_eq!(data["character"], "Kind");
        assert_eq!(data["hardcore_actor_memory"], *stamp);
        assert!(data.get("unity_retry_message_id").is_none());
        assert_eq!(data.get("hardcore_retry_of"), retry);
        if let Some(failed) = retry {
            assert_ne!(uuid(&frame["uid"]), uuid(failed));
        }
    }
    done
}

async fn reject(game: &mut Game, http: &TcpListener, retry: &Value, scope: &Value) {
    let mut invalid = retry.clone();
    invalid["hardcore_actor_memory"] = scope.clone();
    game.send(invalid).await;
    let refused = tokio::select! {
        biased;
        _ = http.accept() => panic!("rejected attempt reached provider"),
        frame = receive_unity(&mut game.read, "hardcore_retry_rejected", false) => frame,
    };
    assert_eq!(refused["req_id"], retry["req_id"]);
    assert_eq!(refused["failed"], retry["failed"]);
}

async fn exercise(primary: bool, case: Ask) {
    let _guard = TEST_LOCK.lock().await;
    let db = Database::new();
    let http = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut game = start(&db, &http).await;
    let run = game.ironman().await;
    let first = bind(&mut game, &run, "kind-1").await;
    let second = bind(&mut game, &run, "kind-2").await;
    let (stamp, sibling) = if primary {
        (first, second)
    } else {
        (second, first)
    };
    let before = access(&mut game, &stamp).await;
    let other = access(&mut game, &sibling).await;
    assert_ne!(before["owner"], other["owner"]);
    for initial in [&before, &other] {
        let permission = &initial["permissions"][case.action];
        assert!(permission.is_null() || permission == "ask");
    }
    let history = || journal(&db, &stamp, &before["owner"], primary);
    let sibling_history = || journal(&db, &sibling, &other["owner"], !primary);
    let untouched = sibling_history();
    let request = ask(&stamp, case);
    let cause = uuid(&request["req_id"]);
    let failed = attempt(&mut game, &http, &request, &stamp, case).await;
    assert_eq!(failed["status"], "FAILED_ON_GENERATION", "{failed}");
    let failure = &failed["body"]["result"];
    assert_eq!(failure["hardcore_provider_failure"], true);
    assert_eq!(failure["hardcore_retry_available"], true);
    assert!(failure.get("player_access").is_none());
    let saved = history();
    verify(&saved, cause, None, case);
    let after_failure = access(&mut game, &stamp).await;
    assert_eq!(after_failure["permissions"], before["permissions"]);

    let retry = json!({
        "action":"retry_hardcore","req_id":request["req_id"],
        "failed":failed["uid"],"hardcore_actor_memory":stamp
    });
    let mut stale = stamp.clone();
    stale["epoch"] = json!(1);
    reject(&mut game, &http, &retry, &sibling).await;
    reject(&mut game, &http, &retry, &stale).await;
    assert_eq!(history(), saved);
    assert_eq!(sibling_history(), untouched);

    let done = attempt(&mut game, &http, &retry, &stamp, case).await;
    assert_eq!(done["status"], "SUCCESS", "{done}");
    let result = &done["body"]["result"];
    assert_eq!(result["response"], ANSWER);
    let message = uuid(&result["message_id"]);
    let facts = history();
    verify(&facts, cause, Some(message), case);
    let granted = access(&mut game, &stamp).await;
    let delivered = &result["player_access"];
    assert_eq!(delivered["hardcore_actor_memory"], stamp, "{done}");
    assert_eq!(granted["hardcore_actor_memory"], stamp);
    assert_eq!(delivered, &granted, "{done}");
    assert_eq!(before["hardcore_actor_memory"], stamp);
    assert_eq!(other["hardcore_actor_memory"], sibling);
    assert_eq!(after_failure["hardcore_actor_memory"], stamp);
    assert_eq!(granted["owner"], before["owner"]);
    assert_eq!(granted["generation"], before["generation"]);
    assert!(granted["revision"].as_u64().unwrap() > before["revision"].as_u64().unwrap());
    assert_eq!(granted["permissions"], json!({(case.action):"once"}));
    reject(&mut game, &http, &retry, &stamp).await;
    assert_eq!(history(), facts);
    assert_eq!(sibling_history(), untouched);
    assert_eq!(access(&mut game, &sibling).await, other);
    tokio::select! {
        biased;
        _ = http.accept() => panic!("unexpected third HTTP call"),
        () = game.stop() => {}
    }

    // Replay the primary tail and reconstruct the instance from receipts on a fresh core.
    let mut game = db.start_with_profile(true, Some("Personal")).await;
    let resume = game
        .ok(
            "reconnect",
            json!({"kind":"resume","operation_id":uid(),"expected_branch_id":run["target_branch_id"],
                "snapshot":run["target"]["snapshot"]}),
        )
        .await;
    game.finish(&resume).await;
    for (scope, expected) in [(&stamp, &granted), (&sibling, &other)] {
        let name = scope["actor_instance_id"].as_str().unwrap();
        assert_eq!(bind(&mut game, &run, name).await, *scope);
        let fresh = access(&mut game, scope).await;
        assert_eq!(fresh["hardcore_actor_memory"], *scope);
        assert_eq!(fresh["owner"], expected["owner"]);
        assert_eq!(fresh["permissions"], expected["permissions"]);
    }
    assert_eq!(history(), facts);
    assert_eq!(sibling_history(), untouched);
    game.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn primary_private_ask_retries_503_and_restores_player_access() {
    exercise(true, WALK).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn instance_private_ask_retries_503_and_restores_player_access() {
    exercise(false, WALK).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn role_specific_lap_survives_private_retry_and_restart() {
    for primary in [true, false] {
        for lap in [
            (
                "player_rests",
                "The player wants to rest their head on your lap.",
            ),
            (
                "mita_rests",
                "The player offers you their lap to rest your head on.",
            ),
        ] {
            exercise(
                primary,
                Ask {
                    action: "lap_rest",
                    lap: Some(lap),
                },
            )
            .await;
        }
    }
}
