use super::{bindings::LocalDisplay, *};
use slint::Model;
use std::fs;

#[test]
fn compact_controller_editor_lifecycle_and_conversation_scope() {
    // Only a temporary catalog and an in-memory window. No launcher or model.
    slint::platform::set_platform(Box::new(LocalDisplay)).unwrap();
    let ui = Studio::new().unwrap();
    let mut app = App::new(&ui);
    let root = std::env::temp_dir().join(format!("compact-ui-{}", Uuid::new_v4().simple()));
    let source = root.join("sample");
    fs::create_dir_all(&source).unwrap();
    fs::write(
        root.join("Cappie.json"),
        r#"{"settings_dir":"sample","data_dir":"data","vision":"off","gemini_preset_id":"43"}"#,
    )
    .unwrap();
    fs::write(source.join("settings.json"), r#"{"LAST_API_PRESET_ID":42}"#).unwrap();
    let make = |name: &str, model: &str, key: &str| {
        serde_json::json!({
            "protocol_id":"openai_compatible_default","name":name,"preferred_model":model,
            "url":"http://127.0.0.1:13456/v1","key":key,
        })
    };
    let fixture = serde_json::json!({"order":[43,42,44],"presets":{
        "43":make("视觉样本","demo-camera","sample-credential-43"),
        "42":make("常用样本","demo-chat","sample-credential-42"),
        "44":make("hidden-sample-credential-44","demo-invalid","sample-credential-44")
    }});
    fs::write(source.join("api_presets.json"), fixture.to_string()).unwrap();
    ui.set_page(7);
    app.editor.load(&ui, &root);
    assert_eq!(ui.get_api_entries().row_count(), 2);
    assert_eq!(ui.get_api_active(), 1);
    assert!(ui.get_api_meta().chat && ui.get_api_secret().is_empty());
    app.api(&ui, "eye", 0);
    assert!(ui.get_api_reveal() && ui.get_api_secret() == "sample-credential-42");
    app.api(&ui, "eye", 0);
    assert!(!ui.get_api_reveal() && ui.get_api_secret().is_empty());
    ui.set_api_filter("camera".into());
    app.api(&ui, "filter", 0);
    assert_eq!(ui.get_api_entries().row_count(), 1);
    let row = ui.get_api_entries().row_data(0).unwrap();
    app.api(&ui, "select", row.index);
    assert!(ui.get_api_meta().camera && !ui.get_api_meta().chat);
    app.api(&ui, "new", 0);
    app.api(&ui, "template", 1);
    assert_eq!(ui.get_api_address(), "https://api.deepseek.com");
    ui.set_api_secret("temporary-edit".into());
    app.api(&ui, "key", 0);
    app.api(&ui, "eye", 0);
    app.api(&ui, "template", 3);
    assert!(ui.get_api_secret().is_empty() && !ui.get_api_reveal());
    app.api(&ui, "select", 1);
    assert!(ui.get_api_failed() && ui.get_api_active() == -1);
    app.api(&ui, "cancel", 0);
    assert!(ui.get_api_meta().camera && !ui.get_api_dirty());
    app.api(&ui, "new", 0);
    app.api(&ui, "template", 3);
    ui.set_api_name("静态测试".into());
    ui.set_api_model("testing/dialog".into());
    app.api(&ui, "edit", 0);
    app.api(&ui, "save", 0);
    assert!(ui.get_api_meta().can_remove && ui.get_api_entries().row_count() == 3);
    app.api(&ui, "remove", 0);
    assert!(ui.get_api_confirmed() && ui.get_api_entries().row_count() == 3);
    app.api(&ui, "remove", 0);
    assert_eq!(ui.get_api_entries().row_count(), 2);
    app.api(&ui, "eye", 0);
    app.tab(&ui, 1);
    assert!(!ui.get_api_reveal() && ui.get_api_secret().is_empty());
    let temp = std::env::temp_dir().canonicalize().unwrap();
    assert_eq!(root.canonicalize().unwrap().parent(), Some(temp.as_path()));
    fs::remove_dir_all(&root).unwrap();
    let key = Uuid::new_v4();
    let kind = CharacterId::Kind;
    let other = CharacterId::Sleepy;
    let message = |actor, body: &str, time| Turn {
        actor: Some(actor),
        who: "角色".into(),
        body: body.into(),
        time,
        player: false,
    };
    let mut s = Snapshot {
        seq: 1,
        chat: vec![message(kind, "书", 10), message(other, "床", 12)],
        ..Default::default()
    };
    s.options.conversation.home = kind;
    app.update(&ui, s.clone(), key);
    app.navigate(&ui, 1);
    ui.set_draft("编辑中的文字".into());
    app.chat_action(&ui, "clear");
    assert_eq!(ui.get_turns().row_count(), 0);
    assert_eq!(ui.get_draft(), "编辑中的文字");
    s.seq += 1;
    s.chat.push(message(kind, "书架", 13));
    app.update(&ui, s.clone(), key);
    assert_eq!(ui.get_turns().row_count(), 1);
    app.chat_action(&ui, "refresh");
    assert_eq!(ui.get_turns().row_count(), 2);
    ui.set_history_open(true);
    ui.set_history_loading(true);
    let history = |seq| Event {
        job: Job::History(kind, seq),
        instance: Some(key),
        result: Ok(Reply {
            ok: true,
            history: Some(s.chat.clone()),
            ..Default::default()
        }),
    };
    app.receive(&ui, history(app.history_seq.wrapping_sub(1)));
    assert!(ui.get_history_loading() && ui.get_records().row_count() == 0);
    app.receive(&ui, history(app.history_seq));
    assert_eq!(ui.get_records().row_count(), 2);
    ui.set_history_search("架".into());
    app.chat_action(&ui, "filter");
    assert_eq!(ui.get_records().row_count(), 1);
    app.target(&ui, other.index() as i32);
    assert_eq!(ui.get_turns().row_data(0).unwrap().body, "床");
    assert!(!ui.get_history_open() && ui.get_records().row_count() == 0);
    assert!(app.rx.try_recv().is_err());
}

#[test]
fn compact_window_keyboard_and_history_after_layout() {
    use slint::platform::{Key, PointerEventButton, WindowEvent};
    use std::cell::Cell;
    slint::platform::set_platform(Box::new(LocalDisplay)).unwrap();
    let ui = Studio::new().unwrap();
    let mut app = App::new(&ui);
    let current = Uuid::new_v4();
    app.update(&ui, Snapshot::default(), current);
    ui.set_page(1);
    let submitted = Rc::new(Cell::new(0u32));
    let count = Rc::clone(&submitted);
    ui.on_submit(move || count.set(count.get() + 1));
    let window = ui.window();
    window.set_size(slint::LogicalSize::new(952., 660.));
    window.dispatch_event(WindowEvent::WindowActiveChanged(true));
    let _ = window.take_snapshot().unwrap();
    let position = slint::LogicalPosition::new(334., 616.);
    let button = PointerEventButton::Left;
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    let tap = |text: slint::SharedString| {
        window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window.dispatch_event(WindowEvent::KeyReleased { text });
    };
    tap("a".into());
    window.dispatch_event(WindowEvent::KeyPressed {
        text: Key::Shift.into(),
    });
    tap(Key::Return.into());
    window.dispatch_event(WindowEvent::KeyReleased {
        text: Key::Shift.into(),
    });
    tap("b".into());
    assert_eq!(ui.get_draft(), "a\nb");
    assert_eq!(submitted.get(), 0);
    tap(Key::Return.into());
    assert_eq!(submitted.get(), 1);
    assert_eq!(ui.get_draft(), "a\nb");
    let actor = app.actor();
    let messages = (1..=17)
        .map(|i| Turn {
            actor: Some(actor),
            who: "角色".into(),
            body: format!("第 {i} 条{}\n末行", "文本换行检查".repeat(12)),
            time: 0,
            player: false,
        })
        .collect::<Vec<_>>();
    ui.set_history_open(true);
    present::records(&ui, &messages, actor);
    // Production uses a one-shot timer after the first layout. Exercise its
    // exact callback here with no wall-clock or background service dependency.
    let before = window.take_snapshot().unwrap();
    ui.invoke_scroll_down();
    let latest = window.take_snapshot().unwrap();
    assert!(
        before.as_bytes() != latest.as_bytes(),
        "history did not scroll"
    );
    // The shape has to end before the history viewport's bottom padding.
    let bubble_pixel = |y: usize| {
        (300..640)
            .filter(|x| {
                let i = (y * 952 + x) * 4;
                latest.as_bytes()[i..i + 3] == [0x22, 0x23, 0x35]
            })
            .count()
    };
    let lowest = (143..644).rev().find(|y| bubble_pixel(*y) > 70).unwrap();
    assert!(
        (615..=636).contains(&lowest),
        "unexpected bubble bottom {lowest}"
    );
    assert_eq!(submitted.get(), 1);
    assert!(app.rx.try_recv().is_err());
}
