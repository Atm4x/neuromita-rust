use super::*;

#[test]
fn sync27_device_scope_and_utf16() {
    let id = Uuid::new_v4();
    let session = "local-test";
    let message = |actor: &str, body: &str, pocket| {
        parse(
            id,
            &format!("\u{feff}{session}\r\n{actor}\r\n{body}"),
            session,
            pocket,
        )
    };
    for a in CharacterId::ALL.into_iter().filter(|a| a.in_native_scene()) {
        let x = message(a.wire(), "第一句\n第二句", false).unwrap();
        assert_eq!(
            (x.actor, x.recipient, x.body.as_str()),
            (a, a.wire(), "第一句\n第二句")
        );
    }
    for name in [
        "07",
        "Mita",
        "Gyaru",
        "GameMaster",
        "../Crazy",
        " shortHair",
    ] {
        assert!(message(name, "无效收件人", false).is_none());
    }
    let body = "🚆".repeat(500);
    let x = message("07", &body, true).unwrap();
    assert_eq!(x.actor, CharacterId::ShortHair);
    assert!(x.device == RemoteDevice::Pocket07);
    assert_eq!(x.recipient, "07");
    assert!(message("07", &format!("{body}！"), true).is_none());
    assert!(message("11", " \t", true).is_none());
    assert!(parse(id, "wrong\nKind\nx", session, true).is_none());
    assert!(key("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA.in", ".in").is_none());
    assert!(key("00000000000000000000000000000000.in", ".in").is_none());
    assert!(key("../bdcfd0f88cce436686bc0ec0b4b9d274.in", ".in").is_none());
}

#[test]
fn sync27_leave_new_owner_and_retain_unread_output() {
    let dir = std::env::temp_dir().join(format!("native-home-{}", Uuid::new_v4()));
    let mut pc = Mailbox::open(&dir, false).unwrap();
    let marker = pc.folder.join("server");
    let guid = Uuid::new_v4().simple().to_string();
    let request = pc.folder.join(format!("{guid}.in"));
    fs::write(&request, format!("{}\nMila\n书页折好了吗", pc.epoch)).unwrap();
    let letter = pc.poll().unwrap().pop().unwrap();
    assert!(!request.exists());
    let out = request.with_extension("out");
    fs::write(&out, "留给客户端的未读回复").unwrap();
    assert!(pc.finish(&letter, "不能覆盖").is_err());
    assert_eq!(fs::read_to_string(&out).unwrap(), "留给客户端的未读回复");
    fs::write(&marker, Uuid::new_v4().simple().to_string()).unwrap();
    drop(pc);
    assert!(marker.exists());
    fs::remove_file(marker).unwrap();
    fs::remove_file(out).unwrap();
    fs::remove_dir(dir.join("HomeChat")).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn sync27_remote_context_has_no_physical_channels() {
    use crate::generation::cappie;
    let ctx = super::super::context(RemoteDevice::Pocket07);
    assert!(ctx.native.camera.is_none() && ctx.native.actor.is_none());
    assert!(ctx.native.fitting.is_none() && ctx.native.invitation.is_none());
    assert!(ctx.validate().is_ok() && ctx.render().contains("07"));
    assert!(cappie::available(CharacterId::ShortHair, Some(&ctx)).is_empty());
    assert!(!ctx.render().contains("remote"));
}
