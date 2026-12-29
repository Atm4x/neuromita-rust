//! Journal ingress through the production Gemini encoder, without GameLink or HTTP.
use super::{GeminiTemplate, GenerationSettings, wire};
use crate::{
    app::{ApplicationConfig, ApplicationLifecycle, RuntimeLimits},
    character::CharacterId,
    generation::{
        GenerationInput, GenerationPreset, GenerationProvider, ProviderFuture, ProviderKind,
        ProviderTemplate, ResponseGenerator, StructuredResponse,
    },
    request::{RequestOutcome, RequestState},
    settings::{AppSettings, SettingsSource},
    timeline::{SessionTimeline, TimelineConfig},
};
use serde_json::{Value, json};
use std::{num::NonZeroUsize, sync::Arc, time::Duration};
use tokio::sync::mpsc;
use uuid::Uuid;

const PLACED: &str = "You saw the player put up a Christmas tree";
const DRESSED: &str = "You saw the player decorate the Christmas tree with baubles and lights";
const PRIVATE: &str = "CopperLanternOnlyCrazy";
const REJECTED: &str = "ChangedTreeReceipt";
const CMD: &str = "sandbox_observations";

fn uid() -> String {
    Uuid::new_v4().simple().to_string()
}

fn branch(catalog: &Value) -> &Value {
    catalog["branches"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["branch_id"] == catalog["active_branch_id"])
        .unwrap()
}

fn publish_and_reopen(database: &std::path::Path) {
    let open = || {
        SessionTimeline::from_config(TimelineConfig::Persistent {
            database: database.to_owned(),
        })
        .unwrap()
    };
    let mut timeline = open();
    let catalog = timeline
        .unity_session_command("catalog", json!({}))
        .unwrap();
    assert_eq!(catalog["sandbox_observations_version"], 1);
    let active = branch(&catalog);
    let head = active["head_sequence"].as_u64().unwrap();
    let batch = |observer: &str, events: Value| {
        json!({
            "action":"timeline", "command":CMD, "protocol_version":1, "req_id":uid(),
            "operation_id":uid(), "expected_branch_id":active["branch_id"],
            "session_id":active["session_id"], "observer_character_id":observer, "events":events
        })
    };
    let packet = batch(
        "Kind",
        json!([
            {"event_id":uid(),"occurred_at_unix_ms":123,"text":PLACED},
            {"event_id":uid(),"occurred_at_unix_ms":124,"text":DRESSED}
        ]),
    );
    let ack = timeline.unity_session_command(CMD, packet.clone()).unwrap();
    assert_eq!(ack["operation_id"], packet["operation_id"]);
    assert_eq!(ack["session_id"], packet["session_id"]);
    assert_eq!(ack["branch_id"], packet["expected_branch_id"]);
    assert_eq!(ack["observer_character_id"], "Kind");
    assert_eq!(
        ack["event_ids"],
        json!([
            packet["events"][0]["event_id"],
            packet["events"][1]["event_id"]
        ])
    );
    drop(timeline);

    let mut timeline = open();
    let mut replay = packet;
    replay["req_id"] = json!(uid());
    assert_eq!(
        timeline.unity_session_command(CMD, replay.clone()).unwrap(),
        ack
    );
    replay["events"][1]["text"] = json!(REJECTED);
    assert!(timeline.unity_session_command(CMD, replay).is_err());
    let control = batch(
        "Crazy",
        json!([
            {"event_id":uid(),"occurred_at_unix_ms":125,"text":PRIVATE}
        ]),
    );
    timeline.unity_session_command(CMD, control).unwrap();
    let after = timeline
        .unity_session_command("catalog", json!({}))
        .unwrap();
    assert_eq!(branch(&after)["head_sequence"], head + 3);
}

struct Capture(mpsc::UnboundedSender<(CharacterId, Value)>);

impl GenerationProvider for Capture {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Gemini
    }

    fn generate(&self, input: GenerationInput, template: ProviderTemplate) -> ProviderFuture<'_> {
        Box::pin(async move {
            let ProviderTemplate::Gemini(template) = template else {
                panic!("unexpected provider")
            };
            let encoded = wire::encode_observed(&input, &template)?;
            let payload = serde_json::to_value(&encoded.body).unwrap();
            self.0.send((input.context.character_id, payload)).unwrap();
            Ok(StructuredResponse::spoken("Understood."))
        })
    }
}

fn check_delivery(kind: bool, text: &str) {
    assert_eq!(text.matches(PLACED).count(), usize::from(kind), "placement");
    assert_eq!(
        text.matches(DRESSED).count(),
        usize::from(kind),
        "decoration"
    );
    assert_eq!(text.matches(PRIVATE).count(), usize::from(!kind), "control");
    assert!(!text.contains(REJECTED));
    for action in [PLACED, DRESSED] {
        let phrase = action.strip_prefix("You saw the player ").unwrap();
        assert_eq!(text.matches(phrase).count(), usize::from(kind));
    }
    if kind {
        assert!(text.find(PLACED).unwrap() < text.find(DRESSED).unwrap());
    }
}

#[tokio::test]
async fn tree_journal_replay_reaches_only_kind_once_per_event() {
    let _guard = crate::runtime::CORE_TEST_MUTEX.lock().await;
    let root = std::env::temp_dir().join(format!("tree-journal-{}", uid()));
    std::fs::create_dir(&root).unwrap();
    let database = root.join("timeline.sqlite");
    publish_and_reopen(&database);

    let (tx, mut rx) = mpsc::unbounded_channel();
    let provider: Arc<dyn GenerationProvider> = Arc::new(Capture(tx));
    let template = GeminiTemplate::google(
        "fixture-model",
        "fixture-only",
        GenerationSettings::new(0.0, 128, Duration::from_secs(5)).unwrap(),
    )
    .unwrap();
    let mut config = ApplicationConfig::minimal(
        GenerationPreset::new(ProviderTemplate::Gemini(template)),
        ResponseGenerator::new([provider]).unwrap(),
        RuntimeLimits {
            request_queue: NonZeroUsize::new(4).unwrap(),
            discovery_buffer: NonZeroUsize::new(8).unwrap(),
            character_commands: NonZeroUsize::new(8).unwrap(),
            presenter_updates: NonZeroUsize::new(8).unwrap(),
            retained_finished: NonZeroUsize::new(8).unwrap(),
        },
        "127.0.0.1:0".parse().unwrap(),
    );
    let mut settings = AppSettings::initial_profile();
    settings.local_control.enabled = false;
    config.settings.source = SettingsSource::initial(settings);
    config.timeline = TimelineConfig::Persistent { database };
    assert!(config.game_link.is_none());
    let app = ApplicationLifecycle::start(config).await.unwrap();
    let mut captures = Vec::new();
    for who in [CharacterId::Kind, CharacterId::Crazy] {
        let handle = app
            .presenter()
            .conversation
            .reply(who, "What happened?".into())
            .unwrap();
        let done = tokio::time::timeout(Duration::from_secs(10), handle.wait())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(
            &done.state,
            RequestState::Finished(RequestOutcome::Success(_))
        ));
        let (owner, payload) = rx.try_recv().expect("missing model input");
        assert_eq!(owner, who);
        assert!(rx.try_recv().is_err(), "unexpected repeated generation");
        captures.push((who, payload));
    }
    app.shutdown().await.unwrap();
    for (who, payload) in captures {
        let kind = who == CharacterId::Kind;
        assert!(payload["contents"].is_array());
        check_delivery(kind, &payload["contents"].to_string());
        check_delivery(kind, &payload.to_string());
    }
}
