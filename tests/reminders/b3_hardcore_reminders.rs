#![cfg(feature = "sqlite-system")]

use std::{num::NonZeroUsize, path::Path, sync::Arc, time::Duration};

use neuromita::{
    api::ChatApi,
    app::{ApplicationConfig, ApplicationLifecycle, RuntimeLimits},
    character::CharacterId,
    game_link::GameLinkConfig,
    generation::{
        GenerationError, GenerationInput, GenerationPreset, GenerationProvider, ProviderFuture,
        ProviderKind, ProviderTemplate, ResponseGenerator, StructuredResponse,
        gemini::{GeminiTemplate, GenerationSettings},
    },
    reminders::{DeliveryState, ManualClock, RemindersApi, UtcInstant},
    request::{RequestOutcome, RequestSource, RequestState, TurnIntent},
    timeline::{
        TimelineConfig,
        domain::{ActorKey, CausalRelation, EventKind},
        storage::SqliteTimelineRepository,
    },
};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    sync::{mpsc, oneshot},
    time::timeout,
};
use uuid::Uuid;

struct Call {
    input: GenerationInput,
    reply: oneshot::Sender<StructuredResponse>,
}

struct Controlled(mpsc::UnboundedSender<Call>);

impl GenerationProvider for Controlled {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Gemini
    }
    fn generate(&self, input: GenerationInput, _: ProviderTemplate) -> ProviderFuture<'_> {
        Box::pin(async move {
            let (reply, receive) = oneshot::channel();
            self.0
                .send(Call { input, reply })
                .map_err(|_| GenerationError::Transport("fixture closed".into()))?;
            receive
                .await
                .map_err(|_| GenerationError::Transport("fixture dropped".into()))
        })
    }
}

async fn start(
    database: &Path,
    clock: Arc<ManualClock>,
) -> (ApplicationLifecycle, mpsc::UnboundedReceiver<Call>) {
    let (send, receive) = mpsc::unbounded_channel();
    let provider: Arc<dyn GenerationProvider> = Arc::new(Controlled(send));
    let preset = GenerationPreset::new(ProviderTemplate::Gemini(
        GeminiTemplate::google(
            "fixture",
            "fixture-unused",
            GenerationSettings::new(0.0, 512, Duration::from_secs(10)).unwrap(),
        )
        .unwrap(),
    ));
    let mut config = ApplicationConfig::minimal(
        preset,
        ResponseGenerator::new([provider]).unwrap(),
        RuntimeLimits {
            request_queue: NonZeroUsize::new(4).unwrap(),
            discovery_buffer: NonZeroUsize::new(16).unwrap(),
            character_commands: NonZeroUsize::new(8).unwrap(),
            presenter_updates: NonZeroUsize::new(16).unwrap(),
            retained_finished: NonZeroUsize::new(16).unwrap(),
        },
        "127.0.0.1:0".parse().unwrap(),
    );
    config.timeline = TimelineConfig::Persistent {
        database: database.to_owned(),
    };
    config.game_link = Some(GameLinkConfig::new("127.0.0.1:0".parse().unwrap()));
    config.reminders.clock = clock;
    config.reminders.start_scheduler = false;
    (ApplicationLifecycle::start(config).await.unwrap(), receive)
}

async fn next(calls: &mut mpsc::UnboundedReceiver<Call>) -> Call {
    timeout(Duration::from_secs(10), calls.recv())
        .await
        .unwrap()
        .unwrap()
}

struct Game(BufReader<TcpStream>);

fn uid() -> String {
    Uuid::new_v4().simple().to_string()
}

impl Game {
    async fn connect(app: &ApplicationLifecycle) -> Self {
        let socket = TcpStream::connect(app.game_link().unwrap().address())
            .await
            .unwrap();
        let mut game = Self(BufReader::new(socket));
        game.send(json!({"action":"hello","client_role":"game"}))
            .await;
        assert_eq!(game.receive("hello_ack").await["owns_player_input"], true);
        game
    }

    async fn send(&mut self, frame: Value) {
        self.0
            .get_mut()
            .write_all(format!("{frame}\n").as_bytes())
            .await
            .unwrap();
    }

    async fn receive(&mut self, kind: &str) -> Value {
        timeout(Duration::from_secs(10), async {
            loop {
                let mut line = String::new();
                assert_ne!(self.0.read_line(&mut line).await.unwrap(), 0);
                let frame: Value = serde_json::from_str(&line).unwrap();
                if frame["type"] == kind {
                    return frame;
                }
            }
        })
        .await
        .unwrap()
    }

    async fn timeline(&mut self, command: &str, mut data: Value) -> Value {
        data["action"] = json!("timeline");
        data["command"] = json!(command);
        data["protocol_version"] = json!(1);
        data["req_id"] = json!(uid());
        self.send(data).await;
        let result = self.receive("timeline_result").await;
        assert_eq!(result["ok"], true, "{result}");
        result["body"].clone()
    }

    async fn pair(&mut self) -> [Value; 2] {
        let ready = self.timeline("hardcore_readiness", json!({})).await;
        let save = |hex: &str| json!({"snapshot_id":uid(),"version":1,"sha256":hex.repeat(64),"scene":"KindHouse"});
        let op = uid();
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
        let pair = std::array::from_fn(|_| {
            json!({"session_id":run["target_session_id"],"expected_branch_id":run["target_branch_id"],
                "actor_id":Uuid::new_v4().to_string(),"template_id":"Kind"})
        });
        for actor in &pair {
            let binding = self.timeline("hardcore_actor_bind", actor.clone()).await;
            assert_eq!(binding["epoch"], 0);
        }
        pair
    }

    async fn schedule(
        &mut self,
        actor: &Value,
        marker: &str,
        calls: &mut mpsc::UnboundedReceiver<Call>,
    ) -> ActorKey {
        let id = &actor["actor_id"];
        self.send(json!({
            "action":"create_task","req_id":uid(),"type":"answer","sender":"Player",
            "character":"Kind","participants":[],"data":{"message":marker},
            "context":{"exact_gameplay_context":"room",
                "hardcore_actor_memory":{"session_id":actor["session_id"],
                    "branch_id":actor["expected_branch_id"],"actor_instance_id":id,
                    "character_id":"Kind","epoch":0},
                "dialogue":{"speaker_actor_id":"Player","responder_actor_id":id,
                    "participants":[{"actor_id":id,"character_id":"Kind"}]}}
        }))
        .await;
        let pending = self.receive("task_update").await;
        assert_eq!(pending["status"], "PENDING", "{pending}");
        let call = next(calls).await;
        let owner = call.input.actor_key();
        assert!(call.input.reminders.is_empty());
        let mut reply = StructuredResponse::spoken("scheduled");
        reply.timer_add = Some(vec![format!("5|{marker}"), format!("60|later-{marker}")]);
        call.reply.send(reply).unwrap();
        loop {
            let result = self.receive("task_update").await;
            assert_eq!(result["uid"], pending["uid"]);
            if result["status"] != "PENDING" {
                assert_eq!(result["status"], "SUCCESS", "{result}");
                break;
            }
        }
        owner
    }
}

fn assert_journal(database: &Path, actor: &Value, owner: ActorKey, own: &str, other: &str) {
    let repo = SqliteTimelineRepository::open(database).unwrap();
    let scope = serde_json::from_value(json!({
        "session_id":actor["session_id"],"branch_id":actor["expected_branch_id"],
        "actor_instance_id":actor["actor_id"],"character_id":"Kind","epoch":0
    }))
    .unwrap();
    let journal = repo.hardcore_actor_view(&scope).unwrap();
    assert_eq!(journal.owner().key(), owner);
    let mut fired = None;
    let mut replies = 0;
    for known in journal.known() {
        let draft = &known.fact.draft;
        let payload = json!(draft.payload).to_string();
        assert!(!payload.contains(other));
        if draft.kind == EventKind::ReminderFired {
            assert!(fired.replace(draft.id).is_none());
            assert!(payload.contains(own));
        }
        if draft.kind == EventKind::CharacterMessage
            && draft.links.iter().any(|link| {
                link.relation == CausalRelation::ReactTo && Some(link.event_id) == fired
            })
        {
            assert!(payload.contains(own));
            replies += 1;
        }
    }
    assert_eq!(replies, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b3_two_kind_timers_resume_once_and_death_discards_only_its_own_schedule() {
    let _core_guard = crate::core_runtime::TEST_LOCK.lock().await;
    let dir = std::env::temp_dir().join(format!("b3-{}", uid()));
    std::fs::create_dir(&dir).unwrap();
    let database = dir.join("timeline.sqlite");
    let clock = Arc::new(ManualClock::new(
        UtcInstant::parse_rfc3339("2026-01-01T00:00:00Z").unwrap(),
    ));
    let (app, mut calls) = start(&database, clock.clone()).await;
    let mut game = Game::connect(&app).await;
    let [a, mut b] = game.pair().await;
    let alpha = game.schedule(&a, "alpha-only", &mut calls).await;
    let beta = game.schedule(&b, "beta-only", &mut calls).await;
    assert_ne!(alpha, beta);
    let primary = RemindersApi::list(CharacterId::Kind).await.unwrap();
    assert_eq!(primary.len(), 2);
    assert!(primary.iter().all(|view| view.text.contains("alpha-only")));
    clock.advance(Duration::from_secs(5));
    assert_eq!(RemindersApi::tick().await.unwrap(), 2);
    let first = next(&mut calls).await;
    let second = next(&mut calls).await;
    assert_ne!(first.input.actor_key(), second.input.actor_key());
    let pending = [&first, &second].map(|call| (call.input.actor_key(), call.input.focus.intent));
    drop(game);
    app.shutdown().await.unwrap();
    drop((first, second));

    let (app, mut calls) = start(&database, clock.clone()).await;
    let mut requests = ChatApi::observe_requests().unwrap();
    assert_eq!(RemindersApi::tick().await.unwrap(), 0);
    let mut seen = Vec::new();
    for _ in 0..2 {
        let call = next(&mut calls).await;
        let owner = call.input.actor_key();
        assert!(!seen.contains(&owner));
        seen.push(owner);
        let (own, other) = if owner == alpha {
            ("alpha-only", "beta-only")
        } else {
            assert_eq!(owner, beta);
            ("beta-only", "alpha-only")
        };
        assert!(matches!(call.input.focus.intent, TurnIntent::React(_)));
        assert!(pending.contains(&(owner, call.input.focus.intent)));
        assert!(call.input.current_input.contains(own));
        assert!(!call.input.current_input.contains(other));
        assert_eq!(call.input.reminders.len(), 1);
        assert_eq!(call.input.reminders[0].text, format!("later-{own}"));
        call.reply.send(StructuredResponse::spoken(own)).unwrap();
    }
    for _ in 0..2 {
        let handle = timeout(Duration::from_secs(10), requests.next())
            .await
            .unwrap()
            .unwrap();
        let result = timeout(Duration::from_secs(10), handle.wait())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(result.metadata.source, RequestSource::Scheduler));
        assert!(matches!(
            result.state,
            RequestState::Finished(RequestOutcome::Success(_))
        ));
    }
    app.shutdown().await.unwrap();
    assert_journal(&database, &a, alpha, "alpha-only", "beta-only");
    assert_journal(&database, &b, beta, "beta-only", "alpha-only");

    let (app, mut calls) = start(&database, clock.clone()).await;
    assert_eq!(RemindersApi::tick().await.unwrap(), 0);
    let snapshot = RemindersApi::snapshot().unwrap();
    assert_eq!(snapshot.deliveries.len(), 1);
    assert_eq!(snapshot.deliveries[0].state, DeliveryState::Delivered);
    let mut game = Game::connect(&app).await;
    b["operation_id"] = json!(uid());
    assert_eq!(game.timeline("hardcore_actor_death", b).await["epoch"], 1);
    clock.advance(Duration::from_secs(55));
    assert_eq!(RemindersApi::tick().await.unwrap(), 1);
    let survivor = next(&mut calls).await;
    assert_eq!(survivor.input.actor_key(), alpha);
    assert!(survivor.input.current_input.contains("later-alpha-only"));
    assert!(calls.try_recv().is_err());
    drop(game);
    app.shutdown().await.unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}
