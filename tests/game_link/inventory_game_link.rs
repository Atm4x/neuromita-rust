#![cfg(feature = "sqlite-system")]

use std::{num::NonZeroUsize, path::PathBuf, sync::Arc, time::Duration};

use neuromita::{
    app::{ApplicationConfig, ApplicationLifecycle, RuntimeLimits},
    game_context::HardcoreTurnScope,
    game_link::GameLinkConfig,
    generation::{
        GenerationError, GenerationInput, GenerationPreset, GenerationProvider, ProviderFuture,
        ProviderKind, ProviderTemplate, ResponseGenerator, StructuredResponse,
        gemini::{GeminiTemplate, GenerationSettings},
    },
    timeline::TimelineConfig,
};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    sync::{mpsc, oneshot},
    time::timeout,
};
use uuid::Uuid;

#[path = "../support/player_gift.rs"]
mod player_gift;

use crate::core_runtime::TEST_LOCK as CORE;
const WAIT: Duration = Duration::from_secs(10);

fn id() -> String {
    Uuid::new_v4().simple().to_string()
}

struct Call(GenerationInput, oneshot::Sender<StructuredResponse>);
struct Provider(mpsc::UnboundedSender<Call>);

impl GenerationProvider for Provider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Gemini
    }

    fn generate(&self, input: GenerationInput, _: ProviderTemplate) -> ProviderFuture<'_> {
        Box::pin(async move {
            let (send, receive) = oneshot::channel();
            assert!(self.0.send(Call(input, send)).is_ok());
            receive
                .await
                .map_err(|_| GenerationError::Transport("fixture closed".into()))
        })
    }
}

struct Fixture {
    app: ApplicationLifecycle,
    calls: mpsc::UnboundedReceiver<Call>,
    root: PathBuf,
}

impl Fixture {
    async fn start() -> Self {
        timeout(WAIT, ApplicationLifecycle::wait_stopped())
            .await
            .expect("previous test did not release Core");
        let root = std::env::temp_dir().join(format!("inventory-link-{}", id()));
        std::fs::create_dir(&root).unwrap();
        let (send, calls) = mpsc::unbounded_channel();
        let provider: Arc<dyn GenerationProvider> = Arc::new(Provider(send));
        let model = GeminiTemplate::google(
            "fixture",
            "unused",
            GenerationSettings::new(0.0, 512, WAIT).unwrap(),
        )
        .unwrap();
        let address = "127.0.0.1:0".parse().unwrap();
        let capacity = NonZeroUsize::new(8).unwrap();
        let mut config = ApplicationConfig::minimal(
            GenerationPreset::new(ProviderTemplate::Gemini(model)),
            ResponseGenerator::new([provider]).unwrap(),
            RuntimeLimits {
                request_queue: capacity,
                discovery_buffer: capacity,
                character_commands: capacity,
                presenter_updates: capacity,
                retained_finished: capacity,
            },
            address,
        );
        config.game_link = Some(GameLinkConfig::new(address));
        config.timeline = TimelineConfig::Persistent {
            database: root.join("timeline.sqlite"),
        };
        config.reminders.start_scheduler = false;
        let app = ApplicationLifecycle::start(config).await.unwrap();
        Self { app, calls, root }
    }

    async fn connect(&self) -> Game {
        let socket = TcpStream::connect(self.app.game_link().unwrap().address())
            .await
            .unwrap();
        let mut game = Game(BufReader::new(socket));
        game.send(&json!({"action":"hello","client_role":"game"}))
            .await;
        assert_eq!(game.read("hello_ack").await["owns_player_input"], true);
        game
    }

    async fn answer(&mut self, task: &Value, intents: &[Value]) {
        let Call(input, reply) = timeout(WAIT, self.calls.recv()).await.unwrap().unwrap();
        assert_eq!(input.context.character_id.as_str(), task["character"]);
        let runtime = input.context.runtime_context.as_ref().unwrap();
        assert_eq!(
            runtime.world.get("player_gift_offer_id"),
            task["data"].get("player_gift_offer_id")
        );
        if task["data"].get("player_gift_offer_id").is_some() {
            player_gift::assert_reaction(&input, task);
        }
        let expected: Option<HardcoreTurnScope> =
            serde_json::from_value(task["context"]["hardcore_actor_memory"].clone()).unwrap();
        assert_eq!(runtime.hardcore_scope, expected);
        let mut response = StructuredResponse::spoken("Let us try.");
        response.segments[0].intents = serde_json::from_value(json!(intents)).unwrap();
        assert!(reply.send(response).is_ok());
    }

    async fn stop(mut self) {
        self.app.shutdown().await.unwrap();
        std::fs::remove_dir_all(self.root).unwrap();
        assert!(self.calls.try_recv().is_err(), "unexpected generation");
    }
}

struct Game(BufReader<TcpStream>);

impl Game {
    async fn send(&mut self, frame: &Value) {
        self.0
            .get_mut()
            .write_all(format!("{frame}\n").as_bytes())
            .await
            .unwrap();
    }

    async fn read(&mut self, kind: &str) -> Value {
        timeout(WAIT, async {
            loop {
                let mut line = String::new();
                assert_ne!(self.0.read_line(&mut line).await.unwrap(), 0);
                let frame: Value = serde_json::from_str(&line).unwrap();
                if frame["type"] == kind {
                    return frame;
                }
                assert!(
                    !matches!(
                        frame["type"].as_str(),
                        Some("task_update" | "error" | "hardcore_retry_rejected")
                    ),
                    "{frame}"
                );
            }
        })
        .await
        .unwrap()
    }

    async fn update(&mut self, status: &str) -> Value {
        let frame = self.read("task_update").await;
        assert_eq!(frame["status"], status, "{frame}");
        frame
    }

    async fn timeline(&mut self, command: &str, mut data: Value) -> Value {
        data["action"] = json!("timeline");
        data["command"] = json!(command);
        data["protocol_version"] = json!(1);
        data["req_id"] = json!(id());
        self.send(&data).await;
        let frame = self.read("timeline_result").await;
        assert_eq!(frame["ok"], true, "{frame}");
        frame["body"].clone()
    }

    async fn hardcore(&mut self) -> Value {
        let ready = self.timeline("hardcore_readiness", json!({})).await;
        let save = |hex: &str| json!({"snapshot_id":id(),"version":1,"sha256":hex.repeat(64),"scene":"KindHouse"});
        let op = id();
        let run = self
            .timeline(
                "prepare",
                json!({"operation_id":op,"kind":"hardcore_new",
                    "expected_branch_id":ready["active_branch_id"],
                    "snapshot":save("a"),"initial_world":save("b")}),
            )
            .await;
        for command in ["commit", "ack"] {
            self.timeline(command, json!({"operation_id":op})).await;
        }
        for actor in ["kind-1", "kind-2"] {
            let binding = self
                .timeline(
                    "hardcore_actor_bind",
                    json!({"session_id":run["target_session_id"],
                        "expected_branch_id":run["target_branch_id"],
                        "actor_id":actor,"template_id":"Kind"}),
                )
                .await;
            assert_eq!(binding["epoch"], 0);
        }
        json!({"session_id":run["target_session_id"],"branch_id":run["target_branch_id"],
            "actor_instance_id":"kind-1","character_id":"Kind","epoch":0})
    }

    async fn reject_retry(&mut self, retry: &Value) {
        self.send(retry).await;
        let rejected = self.read("hardcore_retry_rejected").await;
        assert_eq!(rejected["req_id"], retry["req_id"]);
        assert_eq!(rejected["failed"], retry["failed"]);
    }
}

fn decision(token: &str) -> Value {
    json!({"type":"inventory.respond_to_mita_offer","payload":{"offer_id":token,"accept":true}})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_pending_unity_turn_then_accept_single_digit_on_same_connection() {
    use neuromita::{
        character::CharacterId,
        request::{CancelResult, ProcessingStage, RequestSource, RequestState},
    };

    let _guard = CORE.lock().await;
    let mut fixture = Fixture::start().await;
    let mut game = fixture.connect().await;
    let task = |message: &str| {
        json!({
            "action":"create_task","req_id":Uuid::new_v4(),"type":"answer","sender":"Player",
            "character":"Kind","participants":["Kind"],"data":{"message":message},"context":{}
        })
    };
    let first = task("Do you see the portal?");
    game.send(&first).await;
    let pending = game.update("PENDING").await;
    let Call(_, mut blocked) = timeout(WAIT, fixture.calls.recv()).await.unwrap().unwrap();
    let conversation = &fixture.app.presenter().conversation;
    let mut updates = conversation.observe_requests();
    let turn = timeout(WAIT, async {
        loop {
            let model = updates.borrow_and_update().clone();
            if let Some(row) = model.requests.iter().find(|r| {
                json!(r.metadata.id.0) == pending["uid"]
                    && matches!(
                        r.snapshot.state,
                        RequestState::Processing(ProcessingStage::GeneratingText)
                    )
            }) {
                break row.clone();
            }
            updates.changed().await.unwrap();
        }
    })
    .await
    .expect("blocked game turn must be visible to the presenter");
    let RequestSource::Game(session) = turn.metadata.source else {
        panic!("expected a game turn");
    };
    let request = turn.metadata.id;
    assert!(turn.snapshot.can_cancel());
    let link = fixture.app.game_link().unwrap();
    assert!(link.cancel_unity_request(Uuid::new_v4(), request).is_err());
    assert!(!blocked.is_closed());
    assert!(matches!(
        link.cancel_unity_request(session, request).unwrap(),
        CancelResult::Cancelled | CancelResult::Requested
    ));
    let stopped = game.update("CANCELLED").await;
    assert_eq!(stopped["uid"], pending["uid"]);
    assert_eq!(stopped["body"]["data"]["req_id"], first["req_id"]);
    assert_eq!(stopped["body"]["result"], json!({}));
    timeout(WAIT, blocked.closed())
        .await
        .expect("cancel must drop generation");
    let next = task("1");
    game.send(&next).await;
    let progress = game.update("PENDING").await;
    assert_ne!(progress["uid"], pending["uid"]);
    let Call(_, reply) = timeout(WAIT, fixture.calls.recv()).await.unwrap().unwrap();
    assert!(link.cancel_unity_request(session, request).is_err());
    assert!(reply.send(StructuredResponse::spoken("One.")).is_ok());
    let done = game.update("SUCCESS").await;
    assert_eq!(done["uid"], progress["uid"]);
    assert_eq!(done["body"]["data"]["req_id"], next["req_id"]);
    assert_eq!(done["body"]["result"]["response"], "One.");
    timeout(
        WAIT,
        updates.wait_for(|model| {
            [(&pending, true), (&progress, false)]
                .iter()
                .all(|(frame, cancelled)| {
                    model.requests.iter().any(|r| {
                        json!(r.metadata.id.0) == frame["uid"]
                            && r.snapshot.is_resolved()
                            && matches!(r.snapshot.state, RequestState::Cancelled) == *cancelled
                    })
                })
        }),
    )
    .await
    .expect("both progress entries must resolve")
    .unwrap();
    let finished = conversation.snapshot(CharacterId::Kind).await.unwrap();
    assert_eq!(
        finished
            .messages
            .iter()
            .filter(|m| m.content == "1")
            .count(),
        1
    );
    assert_eq!(
        finished
            .messages
            .iter()
            .filter(|m| m.content == "One.")
            .count(),
        1
    );
    drop(game);
    fixture.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sandbox_inventory_replay_requires_original_recipient_and_stores_one_receipt() {
    let _guard = CORE.lock().await;
    let mut fixture = Fixture::start().await;
    let mut game = fixture.connect().await;
    let token = id();
    let gift = player_gift::offer(&token, json!({}));
    let handoff = json!({
        "action":"create_task","req_id":id(),"type":"answer","sender":"Player",
        "character":"Kind","participants":[],
        "data":{"message":"Offer the item in your right hand."},"context":{}
    });
    let offer =
        json!({"type":"inventory.offer_to_mita","payload":{"target_actor_id":id(),"slot":-1}});
    for (task, action) in [(gift, decision(&token)), (handoff, offer)] {
        game.send(&task).await;
        let pending = game.update("PENDING").await;
        drop(game);
        game = fixture.connect().await;
        let mut wrong = task.clone();
        wrong["character"] = json!("Crazy");
        if wrong["type"] == "react" {
            wrong["data"]["observer_character_id"] = json!("Crazy");
        }
        game.send(&wrong).await;
        assert_eq!(game.update("ABORTED").await["body"]["result"], json!({}));
        game.send(&task).await;
        assert_eq!(game.update("PENDING").await["uid"], pending["uid"]);
        fixture.answer(&task, std::slice::from_ref(&action)).await;
        let accepted = game.update("SUCCESS").await;
        assert_eq!(accepted["uid"], pending["uid"]);
        let result = &accepted["body"]["result"];
        assert_eq!(result["segments"][0]["intents"], json!([action]));
        let receipt = |actor: &str| {
            json!({"action":"action_receipt","character":actor,"data":{"turn_uid":accepted["uid"],
                "receipts":[{"segment":0,"index":0,"field":"intents","seq":1,"status":"applied"}]}})
        };
        game.send(&receipt("Crazy")).await;
        assert_eq!(game.read("error").await["code"], "action_receipt_rejected");
        game.send(&receipt("Kind")).await;
        assert_eq!(game.read("action_receipt_ack").await["stored"], 1);
        let at = fixture.app.at();
        game.send(&task).await;
        let replay = game.update("SUCCESS").await;
        assert_eq!(replay["uid"], accepted["uid"]);
        assert_eq!(&replay["body"]["result"], result);
        game.send(&receipt("Kind")).await;
        assert_eq!(game.read("action_receipt_ack").await["stored"], 0);
        let mut conflicting = receipt("Kind");
        conflicting["data"]["receipts"][0]["status"] = json!("rejected");
        game.send(&conflicting).await;
        assert_eq!(game.read("error").await["code"], "action_receipt_rejected");
        assert_eq!(fixture.app.at(), at);
        assert!(fixture.calls.try_recv().is_err());
    }
    drop(game);
    fixture.stop().await;
}

async fn failed_gift(fixture: &mut Fixture, game: &mut Game) -> (Value, Value) {
    let scope = game.hardcore().await;
    let token = id();
    let action = decision(&token);
    let task = player_gift::offer(
        &token,
        json!({"exact_gameplay_context":"synthetic room",
            "hardcore_actor_memory":scope,
            "dialogue":{"speaker_actor_id":"Player","responder_actor_id":"kind-1",
                "participants":[{"actor_id":"kind-1","character_id":"Kind"}]}}),
    );
    let mut wrong = task.clone();
    wrong["context"]["dialogue"]["responder_actor_id"] = json!("kind-2");
    game.send(&wrong).await;
    assert_eq!(game.update("ABORTED").await["body"]["result"], json!({}));
    game.send(&task).await;
    let original = game.update("PENDING").await;
    for _ in 0..2 {
        fixture
            .answer(&task, &[action.clone(), action.clone()])
            .await;
    }
    let failed = game.update("FAILED_ON_GENERATION").await;
    assert_eq!(failed["uid"], original["uid"]);
    assert_eq!(failed["body"]["result"]["hardcore_retry_available"], true);
    assert!(failed["body"]["result"].get("segments").is_none());
    let retry = json!({"action":"retry_hardcore","req_id":task["req_id"],
        "failed":failed["uid"],"hardcore_actor_memory":scope});
    (task, retry)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hardcore_gift_reconnect_cannot_reactivate_a_failed_attempt() {
    let _guard = CORE.lock().await;
    let mut fixture = Fixture::start().await;
    let mut game = fixture.connect().await;
    let (task, retry) = failed_gift(&mut fixture, &mut game).await;
    drop(game);
    let mut game = fixture.connect().await;
    game.send(&task).await;
    let replay = game.update("FAILED_ON_GENERATION").await;
    assert_eq!(replay["uid"], retry["failed"]);
    assert!(replay["body"]["result"].get("segments").is_none());
    game.reject_retry(&retry).await;
    drop(game);
    fixture.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hardcore_gift_retry_is_single_use_and_bound_to_the_exact_instance() {
    let _guard = CORE.lock().await;
    let mut fixture = Fixture::start().await;
    let mut game = fixture.connect().await;
    let (task, retry) = failed_gift(&mut fixture, &mut game).await;
    let action = decision(task["data"]["player_gift_offer_id"].as_str().unwrap());
    let mut sibling = retry.clone();
    sibling["hardcore_actor_memory"]["actor_instance_id"] = json!("kind-2");
    game.reject_retry(&sibling).await;
    let mut stale = retry.clone();
    stale["hardcore_actor_memory"]["epoch"] = json!(1);
    game.reject_retry(&stale).await;
    assert!(fixture.calls.try_recv().is_err());
    game.send(&retry).await;
    let attempt = game.update("PENDING").await;
    assert_ne!(attempt["uid"], retry["failed"]);
    assert_eq!(
        attempt["body"]["data"]["hardcore_retry_of"],
        retry["failed"]
    );
    game.reject_retry(&retry).await;
    fixture.answer(&task, std::slice::from_ref(&action)).await;
    let done = game.update("SUCCESS").await;
    assert_eq!(done["uid"], attempt["uid"]);
    assert_eq!(
        done["body"]["data"]["hardcore_actor_memory"],
        retry["hardcore_actor_memory"]
    );
    assert_eq!(
        done["body"]["result"]["segments"][0]["intents"],
        json!([action])
    );
    game.reject_retry(&retry).await;
    drop(game);
    let mut game = fixture.connect().await;
    let mut swapped = task.clone();
    swapped["data"]["player_gift_offer_id"] = json!(id());
    game.send(&swapped).await;
    assert_eq!(game.update("ABORTED").await["body"]["result"], json!({}));
    game.send(&task).await;
    assert_eq!(game.update("SUCCESS").await, done);
    game.reject_retry(&retry).await;
    drop(game);
    fixture.stop().await;
}
