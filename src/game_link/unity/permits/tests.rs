use super::*;
use crate::generation::cappie::social::Interaction;
use std::fs;

#[test]
fn wrist_fit_is_specific_to_a_granted_kind_headpat() {
    let id = Uuid::new_v4().simple().to_string();
    let ticket = Uuid::new_v4().simple().to_string();
    let grant = |actor, kind| {
        let granted = ConsoleGrant::issued(actor, kind, &ticket);
        ConsoleGrant::reply(Some(&id), Ok(granted))
    };
    let head = grant(CharacterId::Kind, Head);
    assert_eq!(head["id"], id);
    assert_eq!(
        head["pat_fit"],
        serde_json::json!({"ticket":ticket,"lift_mm":12})
    );
    for reply in [
        grant(CharacterId::Cappie, Head),
        grant(CharacterId::Kind, Face),
        grant(CharacterId::Kind, Kiss),
        grant(CharacterId::Kind, Hold),
        ConsoleGrant::reply(Some(&id), Err(CHANGED)),
    ] {
        assert!(reply.get("pat_fit").is_none());
        assert!(!reply.to_string().contains(&ticket));
    }
}

#[test]
fn sofa_exit_requires_a_settled_live_point_and_still_respects_locks() {
    use serde_json::json;

    let peer = Peer::new(None);
    let mut ctx = json!({"worldPlayer":"KindHouse","worldMita":"KindHouse","is_sitting":false});
    for (id, pose) in [("Sofa up_1", "在沙发上休息"), ("Sofa lie", "躺在沙发上")] {
        let hold = format!(
            "Posture: standing.\nPrimary action: world interaction is active in phase 'Holding'.\nCurrent interaction: 'Sofa' ({id})."
        );
        ctx["world_state"] = json!(hold);
        let check = |ctx: &Value| {
            let scene = cappie::scene_for(CharacterId::Kind, ctx);
            let key = format!("{}当前姿势", crate::panel::model::label(CharacterId::Kind));
            let reported = scene.world[&key].as_str().unwrap();
            (
                reported.to_owned(),
                peer.stand(CharacterId::Kind, ctx, Some(reported))
                    .segment
                    .interactions,
            )
        };
        let (reported, actions) = check(&ctx);
        assert_eq!(reported, pose);
        assert_eq!(actions, ["Stand Up"]);
        for key in ["sequence_active", "is_transitioning", "is_sleeping"] {
            ctx[key] = json!(true);
            assert!(check(&ctx).1.is_empty());
            ctx[key] = json!(false);
        }
        ctx["worldMita"] = json!("CappieHouse");
        assert!(check(&ctx).1.is_empty());
        ctx["worldMita"] = json!("KindHouse");
        for text in [
            hold.replace("Holding", "Entering"),
            hold.replace("'Sofa'", "'Desk'"),
            hold.replace("Current interaction:", "Available interaction:"),
        ] {
            ctx["world_state"] = json!(text);
            assert!(check(&ctx).1.is_empty());
        }
    }
}

#[test]
fn solo_city_needs_this_actors_actual_lift_and_fresh_free_hands() {
    use serde_json::json;
    let scratch = std::env::temp_dir().join(format!("nm-outing-{}", Uuid::new_v4()));
    let root = scratch.join("GameTransfer");
    let pat = root.join("HeadPat");
    let hh = root.join("HandHold");
    fs::create_dir_all(&pat).unwrap();
    fs::create_dir_all(&hh).unwrap();
    let guid = || Uuid::new_v4().simple().to_string();
    let session = guid();
    let offer = guid();
    let ticket = guid();
    let mut peer = Peer::new(Some(NativeTransfer::new(root.clone()).unwrap()));
    let request = json!({"type":"answer","character":"Kind","context":{
        "worldMita":"KindHouse","worldPlayer":"ZeroCityDate","roomMita":-1,"roomPlayer":-1,
        "distance":"1,85","world_state":"Posture: standing.\nMovement mode: follow."}});
    assert!(peer.carried_companion(&request).is_none());
    peer.hello(
        &json!({"client_role":"game","nm_root":root}),
        &mut json!({}),
    );
    fs::write(pat.join("session"), &session).unwrap();
    let done = pat.join("Kind.Carry.done");
    let state = hh.join("state");
    let beat = now();
    let hands = |actor: &str, mode: &str, age: u64| {
        format!("HH2|{session}|{ticket}|{actor}|{mode}|{}", beat - age)
    };
    fs::write(&state, hands("Kind", "walk", 0)).unwrap();
    fs::write(&done, format!("{session}|{offer}")).unwrap();
    let bind = |actor, lift| {
        let mut s = peer.link.as_ref().unwrap().lock().unwrap();
        s.focus = Some(actor);
        s.bound = Some(session.clone());
        s.last_lift = lift;
    };
    bind(CharacterId::Kind, None);
    assert!(peer.carried_companion(&request).is_none());
    bind(
        CharacterId::Kind,
        Some((CharacterId::Cappie, offer.clone())),
    );
    assert!(peer.carried_companion(&request).is_none());
    bind(
        CharacterId::Cappie,
        Some((CharacterId::Kind, offer.clone())),
    );
    assert!(peer.carried_companion(&request).is_none());
    bind(CharacterId::Kind, Some((CharacterId::Kind, offer.clone())));
    let venue = peer.carried_companion(&request).unwrap();
    assert_eq!(venue["context"]["worldMita"], "ZeroCityDate");
    assert_eq!(venue["context"]["outingHolding"], false);
    assert_eq!(request["context"]["worldMita"], "KindHouse");
    for (key, value) in [
        ("distance", json!(0)),
        ("distance", json!(-1)),
        ("distance", json!(650)),
        ("distance", json!("NaN")),
        ("roomMita", json!(0)),
        ("roomPlayer", json!(0)),
        ("worldMita", json!("UnknownHouse")),
        ("worldPlayer", json!("CappieHouse")),
        ("cityMita", json!("西桥")),
        ("outingHolding", json!(true)),
        ("sequence_active", json!(true)),
        ("is_sitting", json!(true)),
        ("is_transitioning", json!(true)),
        ("world_state", json!("Posture: sleeping.")),
    ] {
        let mut changed = request.clone();
        changed["context"][key] = value;
        assert!(peer.carried_companion(&changed).is_none(), "{key}");
    }
    for bad in [
        hands("Kind", "walk", 7),
        hands("Cappie", "walk", 0),
        hands("Kind", "hold", 0),
        hands("Kind", "walk", 0).replace(&session, &guid()),
        hands("Kind", "walk", 0).replace(&ticket, "bad"),
    ] {
        fs::write(&state, bad).unwrap();
        assert!(peer.carried_companion(&request).is_none());
    }
    fs::write(&state, hands("Kind", "walk", 0)).unwrap();
    fs::write(&done, format!("{session}|{}", guid())).unwrap();
    assert!(peer.carried_companion(&request).is_none());
    fs::write(&done, format!("{session}|{offer}")).unwrap();
    fs::write(pat.join("session"), guid()).unwrap();
    assert!(peer.carried_companion(&request).is_none());
    fs::remove_file(state).unwrap();
    fs::remove_file(done).unwrap();
    fs::remove_file(pat.join("session")).unwrap();
    for path in [hh, pat, root, scratch] {
        fs::remove_dir(path).unwrap();
    }
}

#[cfg(windows)]
#[test]
fn carried_permit_survives_a_native_reader_until_withdrawal_can_finish() {
    use std::os::windows::fs::OpenOptionsExt;
    let root = std::env::temp_dir().join(format!("nm-carry-share-{}", Uuid::new_v4()));
    let pat = root.join("HeadPat");
    fs::create_dir_all(&pat).unwrap();
    let session = Uuid::new_v4().simple().to_string();
    fs::write(pat.join("session"), &session).unwrap();
    let grant = || {
        Offer::create(
            &root,
            &session,
            Interaction::Carry,
            &Proof::default(),
            now(),
        )
        .unwrap()
    };
    let old = grant();
    let path = pat.join("Cappie.Carry");
    let reader = || {
        fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap()
    };
    let lock = reader();
    assert!(old.withdraw(&root, &session, now()).is_err());
    assert!(fs::read_to_string(&path).unwrap().contains(&old.id));
    std::thread::scope(|scope| {
        scope.spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(6));
            drop(lock);
        });
        old.withdraw(&root, &session, now()).unwrap();
    });
    assert!(!path.exists());
    let fresh = grant();
    assert_ne!(fresh.id, old.id);
    old.withdraw(&root, &session, now()).unwrap();
    assert!(fs::read_to_string(&path).unwrap().contains(&fresh.id));
    fs::write(pat.join("session"), Uuid::new_v4().simple().to_string()).unwrap();
    fresh.withdraw(&root, &session, now()).unwrap();
    assert!(path.exists());
    fs::remove_file(path).unwrap();
    fs::remove_file(pat.join("session")).unwrap();
    fs::remove_dir(pat).unwrap();
    fs::remove_dir(root).unwrap();
}

#[test]
fn cappie_permit_session_bound_epoch_and_files() {
    let scratch = std::env::temp_dir().join(format!("nm-bridge-{}", Uuid::new_v4()));
    let root = scratch.join("GameTransfer");
    fs::create_dir_all(root.join("HeadPat")).unwrap();
    let id = Uuid::new_v4().simple().to_string();
    let marker = root.join("HeadPat/session");
    fs::write(&marker, &id).unwrap();
    let malformed = root.join("HeadPat/Cappie.permit");
    fs::write(&malformed, vec![32u8; 201]).unwrap();
    assert!(wire::read(&root, "HeadPat/Cappie.permit").is_none());
    assert!(Offer::create(&root, &id, Interaction::Head, &Proof::default(), 107).is_err());
    assert_eq!(fs::metadata(&malformed).unwrap().len(), 201);
    fs::remove_file(malformed).unwrap();
    let ticket = Offer::create(&root, &id, Interaction::Kiss, &Proof::default(), 128).unwrap();
    let path = root.join("HeadPat/Cappie.kiss");
    fs::write(&path, "newer ticket from the client").unwrap();
    ticket.withdraw(&root, &id, 151).unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "newer ticket from the client"
    );
    fs::remove_file(path).unwrap();
    fs::remove_file(marker).unwrap();
    fs::remove_dir(root.join("HeadPat")).unwrap();
    fs::remove_dir(root).unwrap();
    fs::remove_dir(scratch).unwrap();
}

#[test]
fn cappie_permit_deadline_and_consumption() {
    let scratch = std::env::temp_dir().join(format!("nm-deadline-{}", Uuid::new_v4()));
    let root = scratch.join("GameTransfer");
    let pat = root.join("HeadPat");
    fs::create_dir_all(&pat).unwrap();
    let peer = Uuid::new_v4().simple().to_string();
    fs::write(pat.join("session"), &peer).unwrap();
    let mut state = Session {
        automatic: Default::default(),
        accepted: None,
        transfer: NativeTransfer::new(root.clone()).unwrap(),
        initial: None,
        bound: Some(peer.clone()),
        last_lift: None,
        offer: None,
        last: None,
        focus: None,
        pending: None,
    };
    let grant = |kind| Offer::create(&root, &peer, kind, &Proof::default(), now() - 90).unwrap();
    let actor = CharacterId::Cappie;
    assert!(!state.can_suggest(actor));
    state.automatic.insert(actor, None);
    assert!(state.can_suggest(actor));
    assert!(!state.can_suggest(CharacterId::Crazy));
    let id = Uuid::new_v4();
    state.focus = Some(actor);
    state.pending = Some(Proposal {
        id,
        automatic: true,
    });
    assert!(!state.can_suggest(actor));
    state.set_automatic(CharacterId::Crazy, false);
    assert!(state.is_pending(id));
    state.set_automatic(actor, false);
    state.set_automatic(actor, true);
    assert!(!state.is_pending(id));
    state.pending = Some(Proposal {
        id,
        automatic: false,
    });
    state.set_automatic(actor, false);
    assert!(state.is_pending(id));
    state.pending = None;
    state
        .automatic
        .insert(actor, Some(std::time::Instant::now()));
    assert!(!state.can_suggest(actor));
    state.automatic.insert(
        actor,
        Some(std::time::Instant::now() - Duration::from_secs(91)),
    );
    assert!(state.can_suggest(actor));
    state.offer = Some(grant(Interaction::Face));
    assert!(!state.can_suggest(actor));
    state.refresh().unwrap();
    assert!(state.offer.is_none());
    assert!(!pat.join("Cappie.FacePat").exists());
    let carry = grant(Interaction::Carry);
    fs::write(
        pat.join("Cappie.Carry.done"),
        format!("{peer}|{}", carry.id),
    )
    .unwrap();
    state.offer = Some(carry);
    state.refresh().unwrap();
    assert!(state.offer.as_ref().unwrap().consumed);
    assert!(pat.join("Cappie.Carry").exists());
    drop(state);
    assert!(!pat.join("Cappie.Carry").exists());
    fs::remove_file(pat.join("Cappie.Carry.done")).unwrap();
    fs::remove_file(pat.join("session")).unwrap();
    fs::remove_dir(pat).unwrap();
    fs::remove_dir(root).unwrap();
    fs::remove_dir(scratch).unwrap();
}

#[test]
fn unavailable_body_contact_provides_the_model_with_status_only() {
    let peer = Peer::new(None);
    for text in ["现在能给我一个拥抱吗", "让我牵住你的手好不好", "/许可 摸脸"]
    {
        let req = serde_json::json!({"character":"Kind","type":"answer","data":{"message":text},
            "context":{"world_state":"Posture: standing."}});
        let mut scene = cappie::scene_for(CharacterId::Kind, &req["context"]);
        let mut pending = None;
        let order = peer
            .prepare(&req, &mut scene, &mut pending, None)
            .expect(text);
        assert!(pending.is_none() && scene.native.invitation.is_none());
        let brief = order.action_brief(text, CharacterId::Kind).expect(text);
        assert!(brief.contains(NOT_READY));
        assert!(!brief.contains("[[allow:"));
        assert!(order.segment.animations.is_empty() && order.segment.interactions.is_empty());
    }
}

#[test]
fn relayed28_device_click_is_single_use_across_socket_replacement() {
    let dir = std::env::temp_dir()
        .join(Uuid::new_v4().to_string())
        .join("GameTransfer");
    let t = NativeTransfer::new(dir).unwrap();
    let mut first = Peer::new(Some(t.clone()));
    let mut later = Peer::new(Some(t));
    let id = Uuid::new_v4();
    later.instance = first.instance;
    assert!(first.first_click(Channel::Console, id));
    first.end_peer();
    assert!(!later.first_click(Channel::Console, id));
    assert!(later.first_click(Channel::Closet, id));
    assert!(!later.first_click(Channel::Closet, id));
    later.end_peer();
    assert!(later.first_click(Channel::Console, id));
}

#[test]
fn relayed28_expired_accepted_pair_cannot_inherit_a_later_animation() {
    let root = std::env::temp_dir()
        .join(Uuid::new_v4().to_string())
        .join("GameTransfer");
    let who = CharacterId::Cappie;
    let mut peer = Peer::new(Some(NativeTransfer::new(root.clone()).unwrap()));
    let mut ack = serde_json::json!({});
    peer.hello(
        &serde_json::json!({"client_role":"game","nm_root":root,"nm_session":Uuid::new_v4()}),
        &mut ack,
    );
    let trail = Trail::new(
        Uuid::new_v4(),
        who,
        Uuid::new_v4(),
        None,
        Default::default(),
    );
    let step = trail.offer("拥抱", "temporary-id");
    step.advance(Phase::Received);
    {
        let mut state = peer.link.as_ref().unwrap().lock().unwrap();
        state.focus = Some(who);
        state.accepted = Some(Accepted {
            actor: who,
            kind: Hug,
            evidence: step,
            at: std::time::Instant::now() - Duration::from_secs(31),
        });
    }
    peer.observe(&serde_json::json!({"type":"answer","character":"Cappie","context":{"world_state":"Exclusive sequence: 'hug' is active."}}));
    let mut body = serde_json::json!({});
    trail.decorate(&mut body);
    assert_eq!(body["action_receipts"][0]["phase"], "received");
    assert!(
        peer.link
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .accepted
            .is_none()
    );
}

#[test]
fn relayed28_a_failed_grant_never_creates_an_issued_invitation() {
    let trail = Trail::new(
        Uuid::new_v4(),
        CharacterId::Kind,
        Uuid::new_v4(),
        None,
        Default::default(),
    );
    trail.not_issued("抱起");
    let mut frame = serde_json::json!({});
    trail.decorate(&mut frame);
    assert_eq!(frame["action_receipts"][0]["phase"], "not_issued");
    assert_eq!(frame["action_receipts"].as_array().unwrap().len(), 1);
}
