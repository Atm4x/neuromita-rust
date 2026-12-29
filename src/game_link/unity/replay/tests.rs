use super::super::receipts::{Observed, Phase};
use super::*;
use crate::{generation::cappie, timeline::domain::BranchId};

struct Rig {
    cache: Cache,
    peer: Uuid,
    link: Uuid,
    selection: watch::Sender<TimelineSelection>,
    epochs: watch::Sender<u64>,
}
impl Rig {
    fn new() -> Self {
        Self {
            cache: Cache::default(),
            peer: Uuid::new_v4(),
            link: Uuid::new_v4(),
            selection: watch::channel(TimelineSelection {
                branch_id: BranchId::new(),
                generation: 4,
            })
            .0,
            epochs: watch::channel(3).0,
        }
    }
    fn owner(&self) -> Owner<'_> {
        Owner {
            peer: self.peer,
            connection: self.link,
            actor: CharacterId::Cappie,
            panel: None,
            fence: Fence {
                selection: self.selection.subscribe(),
                epochs: self.epochs.subscribe(),
                admission: TimelineAdmission {
                    selection: *self.selection.borrow(),
                    context_epoch: *self.epochs.borrow(),
                },
            },
        }
    }
    fn new_task(&self, id: usize, before: Scene) -> Arc<Entry> {
        let Admission::First(entry) = self.cache.begin(self.owner(), &packet(id), before).unwrap()
        else {
            panic!("unexpected duplicate")
        };
        entry
    }
    fn retry(&self, req: Value) -> Result<Admission, &'static str> {
        self.cache.begin(self.owner(), &req, Scene::default())
    }
}

fn packet(id: usize) -> Value {
    json!({"type":"answer","character":"Cappie","req_id":id,"action":"create_task",
        "context":{"roomMita":2},"data":{"message":"给琴盒系上墨绿色的结吧"}})
}
fn result(segments: Value) -> Value {
    json!({"status":"SUCCESS","result":{"response_protocol_version":2,
        "response":"结好啦","segments":segments,"voiceover_path":"hidden.wav","audio_path":"hidden.wav",
        "unrecognized_command":"never replay","silero_connected":true}})
}
fn scene(room: i64, state: &str) -> Scene {
    let ctx = json!({"worldMita":"home","worldPlayer":"home","roomMita":room,"roomPlayer":room,
        "world_state":state,"runtime_static_catalog":"Available Outfits. Copy IDs exactly.\n- MainClothes: default\n- SchoolClothes: uniform (variants: white — light)\nExamples:\nCatMelody: fun"});
    Scene::read(&ctx, Some(&cappie::player_scene(&ctx)))
}
fn emit(entry: &Entry, segments: Value) -> Value {
    entry
        .publish(result(segments), |_| {}, |frame| frame)
        .unwrap()
}

#[test]
fn reli28_concurrent_entrants_share_only_one_producer() {
    let rig = Rig::new();
    let gate = std::sync::Barrier::new(8);
    let answers = std::thread::scope(|s| {
        let handles: Vec<_> = (0..8)
            .map(|_| {
                s.spawn(|| {
                    gate.wait();
                    match rig.retry(packet(801)).unwrap() {
                        Admission::First(e) => (true, e.uid),
                        Admission::Existing(e) => (false, e.uid),
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(answers.iter().filter(|a| a.0).count(), 1);
    assert!(answers.iter().all(|a| a.1 == answers[0].1));
}

#[test]
fn reli28_first_queued_frame_owns_effects_even_when_status_is_requested() {
    let rig = Rig::new();
    let e = rig.new_task(802, Scene::default());
    e.publish(
        json!({"status":"PENDING"}),
        |_| panic!(),
        |b| assert_eq!(b["status"], "PENDING"),
    )
    .unwrap();
    assert_eq!(e.repeat()["status"], "PENDING");
    let original = e
        .publish(
            result(json!([
                {"text":"结好啦","clothes":["CatMelody"],"emotions":["smile"]},
                {"text":"","animations":["Mita Hello"],"commands":["camera_snapshot"]}
            ])),
            |_| {},
            |frame| {
                assert!(e.finished.try_lock().is_err());
                frame
            },
        )
        .unwrap();
    assert_eq!(original["action_receipts"].as_array().unwrap().len(), 4);
    assert_eq!(original["action_receipts"][2]["step"], 3);
    assert_eq!(
        original["result"]["segments"][1]["commands"][0],
        "camera_snapshot"
    );
    assert!(
        e.publish(result(json!([])), |_| panic!(), |_| panic!())
            .is_none()
    );
    let replay = e.repeat();
    assert_eq!(
        replay["body"]["result"],
        json!({"response_protocol_version":2,
        "segments":[{"text":"结好啦"}],"response":"结好啦","voiceover_path":"","audio_path":"","silero_connected":false})
    );
    assert_eq!(
        replay["body"]["action_receipts"],
        original["action_receipts"]
    );
}

#[test]
fn reli28_reconnect_preserves_owner_but_rejects_conflicts_or_swapped_actors() {
    let mut r = Rig::new();
    let e = r.new_task(803, Scene::default());
    r.link = Uuid::new_v4();
    let mut reconnect = packet(803);
    reconnect["session_id"] = json!(r.link);
    reconnect["client_role"] = json!("game");
    assert!(matches!(r.retry(reconnect),Ok(Admission::Existing(v)) if v.uid==e.uid));
    let mut changed = packet(803);
    changed["context"]["roomMita"] = 1.into();
    assert!(matches!(r.retry(changed), Err("request_conflict")));
    let mut other = r.owner();
    other.actor = CharacterId::Kind;
    assert!(matches!(
        r.cache.begin(other, &packet(803), Scene::default()),
        Err("request_conflict")
    ));
    r.peer = Uuid::new_v4();
    assert!(r.cache.find(r.peer, e.uid).is_none());
    assert_ne!(e.uid, r.new_task(803, Scene::default()).uid);
}

#[test]
fn reli28_reset_and_branch_reselection_hide_stale_text_and_suppress_late_effects() {
    let r = Rig::new();
    let finished = r.new_task(804, Scene::default());
    finished.disconnect(Some("已经接受的旧回复"));
    r.epochs.send_replace(4);
    assert!(matches!(r.retry(packet(804)), Err("request_retired")));
    assert!(!finished.read().to_string().contains("已经接受"));
    let pending = r.new_task(805, Scene::default());
    r.selection.send_modify(|s| s.generation += 1);
    let frame = pending
        .publish(result(json!([])), |_| panic!(), |v| v)
        .unwrap();
    assert_eq!(frame["status"], "CANCELLED");
    assert!(r.cache.find(r.peer, pending.uid).is_none());
}

#[test]
fn reli28_detached_commit_is_text_only_and_precommit_close_stays_cancelled() {
    let r = Rig::new();
    let accepted = r.new_task(806, Scene::default());
    accepted.detach();
    assert!(
        accepted
            .publish(result(json!([])), |_| panic!(), |_| panic!())
            .is_none()
    );
    accepted.disconnect(Some("门口的风铃刚响过。"));
    assert_eq!(
        accepted.read()["result"]["segments"],
        json!([{"text":"门口的风铃刚响过。"}])
    );
    let cancelled = r.new_task(807, Scene::default());
    cancelled.detach();
    cancelled.disconnect(None);
    cancelled.disconnect(Some("迟到的文本"));
    assert_eq!(cancelled.read()["status"], "CANCELLED");
    assert!(cancelled.read()["result"]["segments"].is_null());
}

#[test]
fn reli28_malformed_id_never_allocates_a_task_or_shares_unkeyed_input() {
    let r = Rig::new();
    for invalid in [json!(false), json!({"x":3}), json!("界".repeat(90))] {
        let mut v = packet(808);
        v["req_id"] = invalid;
        assert!(matches!(r.retry(v), Err("invalid_req_id")));
    }
    assert!(r.cache.0.lock().unwrap().tasks.is_empty());
    for _ in 0..2 {
        assert!(matches!(
            r.retry(json!({"character":"Cappie"})),
            Ok(Admission::First(_))
        ));
    }
    assert_eq!(r.cache.0.lock().unwrap().tasks.len(), 2);
}

#[test]
fn reli28_capacity_preserves_running_tasks_and_blocks_evicted_ids() {
    let r = Rig::new();
    for n in 0..RECENT {
        r.new_task(1000 + n, Scene::default());
    }
    assert!(matches!(r.retry(packet(999)), Err("receipt_capacity")));
    let entry = r.cache.0.lock().unwrap().tasks[3].clone();
    entry.disconnect(None);
    let accepted = r.new_task(999, Scene::default());
    assert!(matches!(r.retry(packet(1003)), Err("request_retired")));
    assert!(matches!(r.retry(packet(1000)), Ok(Admission::Existing(_))));
    assert!(r.cache.find(r.peer, accepted.uid).is_some());
}

#[test]
fn reli28_expired_pending_head_cannot_purge_young_replies() {
    let r = Rig::new();
    r.new_task(809, Scene::default());
    r.new_task(810, Scene::default())
        .disconnect(Some("仍然有效"));
    {
        let mut cache = r.cache.0.lock().unwrap();
        Arc::get_mut(&mut cache.tasks[0]).unwrap().born =
            Instant::now() - KEEP - Duration::from_secs(1);
    }
    r.new_task(811, Scene::default());
    assert!(matches!(r.retry(packet(809)), Err("request_retired")));
    assert!(
        matches!(r.retry(packet(810)),Ok(Admission::Existing(e)) if e.read()["result"]["response"]=="仍然有效")
    );
}

#[test]
fn reli28_ack_is_bound_to_request_actor_socket_and_step_and_cannot_regress() {
    let r = Rig::new();
    let e = r.new_task(812, Scene::default());
    let sent = emit(&e, json!([{"animations":["Mita Cheerful","Mita Hello"]}]));
    let steps = &sent["action_receipts"];
    let mut receipt = json!({"character":"Cappie","session_id":r.link,"req_id":812,
        "task_uid":e.uid,"action_id":steps[1]["action_id"],"phase":"started"});
    assert_eq!(
        e.acknowledge(Uuid::new_v4(), &receipt),
        Err("wrong_action_owner")
    );
    for (field, bad) in [
        ("req_id", json!(813)),
        ("character", json!("Mila")),
        ("session_id", json!(Uuid::new_v4())),
        ("task_uid", json!(Uuid::new_v4())),
    ] {
        let mut fake = receipt.clone();
        fake[field] = bad;
        assert_eq!(e.acknowledge(r.link, &fake), Err("wrong_action_owner"));
    }
    e.acknowledge(r.link, &receipt).unwrap();
    receipt["phase"] = "received".into();
    assert_eq!(e.acknowledge(r.link, &receipt), Err("stale_receipt"));
    receipt["phase"] = "failed".into();
    e.acknowledge(r.link, &receipt).unwrap();
    receipt["phase"] = "completed".into();
    assert_eq!(e.acknowledge(r.link, &receipt), Err("stale_receipt"));
    assert_eq!(e.read()["action_receipts"][0]["phase"], "issued");
    assert_eq!(e.read()["action_receipts"][1]["phase"], "failed");
}

#[test]
fn reli28_neither_an_invitation_nor_a_menu_animation_proves_playback() {
    let r = Rig::new();
    let e = r.new_task(814, Scene::default());
    let act = e.trail.offer("深情对视", "private-ticket");
    let sent = emit(&e, json!([{"animations":["深情对视"]}]));
    assert_eq!(sent["action_receipts"].as_array().unwrap().len(), 1);
    assert!(!sent.to_string().contains("private-ticket"));
    let id = Uuid::parse_str(sent["action_receipts"][0]["action_id"].as_str().unwrap()).unwrap();
    assert_eq!(e.trail.acknowledge(id, "completed"), Err("inactive_action"));
    assert!(act.advance(Phase::Received));
    assert!(act.advance(Phase::Started));
    assert!(act.advance(Phase::Cancelled));
    assert!(!act.advance(Phase::Released));
    assert_eq!(e.read()["action_receipts"][0]["phase"], "cancelled");
}

#[test]
fn reli28_overlay_and_pose_observation_require_a_change_in_the_same_place() {
    let r = Rig::new();
    let before = "Posture: sitting.\n- outfit: MainClothes";
    let after = "Posture: standing.\n- outfit: MainClothes\nCurrently wearing: CatMelody.";
    let e = r.new_task(815, scene(1, before));
    emit(
        &e,
        json!([{"interactions":["Stand Up"]},{"clothes":["CatMelody"]},{"animations":["Mita Hello"]}]),
    );
    e.trail.observe(&scene(1, after), &mut Observed::default());
    let a = e.read();
    assert_eq!(a["action_receipts"][0]["phase"], "observed");
    assert_eq!(a["action_receipts"][1]["phase"], "observed");
    assert_eq!(a["action_receipts"][2]["phase"], "issued");
    let old = r.new_task(816, scene(2, before));
    emit(&old, json!([{"interactions":["Stand Up"]}]));
    old.trail
        .observe(&scene(1, after), &mut Observed::default());
    assert_eq!(old.read()["action_receipts"][0]["phase"], "unconfirmed");
}

#[test]
fn reli28_newer_outfit_intent_supersedes_older_without_false_success() {
    let r = Rig::new();
    let first = r.new_task(817, scene(1, "- outfit: MainClothes"));
    let latest = r.new_task(818, scene(1, "- outfit: SchoolClothes\n- variant: white"));
    emit(&first, json!([{"clothes":["CatMelody"]}]));
    emit(&latest, json!([{"clothes":["SchoolClothes, white"]}]));
    let mut seen = Observed::default();
    let actual = scene(1, "- outfit: MainClothes\nCurrently wearing: CatMelody.");
    for e in [&latest, &first] {
        e.trail.observe(&actual, &mut seen);
    }
    assert_eq!(first.read()["action_receipts"][0]["phase"], "unconfirmed");
    latest.trail.observe(
        &scene(1, "- outfit: SchoolClothes\n- variant: white"),
        &mut Observed::default(),
    );
    assert_eq!(latest.read()["action_receipts"][0]["phase"], "issued");
}

#[test]
fn relayed28_explicit_result_can_refine_an_observation_until_disconnect() {
    let rig = Rig::new();
    let entry = rig.new_task(829, scene(3, "Posture: sitting."));
    let control = emit(&entry, json!([{"interactions":["Stand Up"]}]));
    entry
        .trail
        .observe(&scene(3, "Posture: standing."), &mut Observed::default());
    assert_eq!(entry.read()["action_receipts"][0]["phase"], "observed");
    let ack = json!({"character":"Cappie","session_id":rig.link,"req_id":829,"task_uid":entry.uid,
        "action_id":control["action_receipts"][0]["action_id"],"phase":"completed"});
    entry.acknowledge(rig.link, &ack).unwrap();
    assert_eq!(entry.read()["action_receipts"][0]["phase"], "completed");
    entry.detach();
    assert_eq!(entry.acknowledge(rig.link, &ack), Err("wrong_action_owner"));
}

#[test]
fn feedback_only_crosses_completed_turns_of_the_same_live_owner() {
    let r = Rig::new();
    let old = r.new_task(922, scene(1, "Posture: sitting."));
    let next = r.new_task(923, scene(1, "Posture: standing."));
    assert!(!old.can_inform(&next));
    emit(&old, json!([{"interactions":["Stand Up"]}]));
    assert!(old.can_inform(&next));
    for i in 0..3 {
        let mut owner = r.owner();
        match i {
            0 => owner.connection = Uuid::new_v4(),
            1 => owner.actor = CharacterId::Kind,
            _ => owner.peer = Uuid::new_v4(),
        }
        let Admission::First(other) = r
            .cache
            .begin(owner, &packet(930 + i), scene(1, ""))
            .unwrap()
        else {
            panic!()
        };
        assert!(!old.can_inform(&other));
    }
    assert!(!old.can_inform(&r.new_task(924, scene(2, ""))));
    assert!(!old.can_inform(&r.new_task(925, Scene::default())));
    r.epochs.send_replace(4);
    assert!(!old.can_inform(&r.new_task(926, scene(1, ""))));
    let fresh = r.new_task(927, scene(1, ""));
    emit(&fresh, json!([{"emotions":["smile"]}]));
    r.selection.send_modify(|s| s.generation += 1);
    assert!(!fresh.can_inform(&r.new_task(928, scene(1, ""))));
    let closing = r.new_task(929, scene(1, ""));
    emit(&closing, json!([{"interactions":["Stand Up"]}]));
    closing.detach();
    assert!(!closing.can_inform(&r.new_task(940, scene(1, ""))));
}
