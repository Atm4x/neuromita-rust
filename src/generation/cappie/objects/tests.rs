use super::*;
use serde_json::json;

#[test]
fn only_the_exact_room_action_may_be_selected() {
    for (line, name) in [
        ("请坐沙发后侧", "sofa up back"),
        ("你能坐在沙发前侧吗？", "sofa up front"),
        ("去坐沙发右二吧", "Sofa right_2"),
        ("躺在沙发上吧。", "Sofa lie"),
        ("上床准备睡觉", "Bed prepare sleep"),
    ] {
        let scene = json!({"world_state":"Posture: standing.","available_interactions":
            format!("- '{name}' (Seat) [Available]")});
        assert_eq!(plan(line, &scene).unwrap().segment.interactions, [name]);
        assert!(plan(&format!("别{line}"), &scene).is_none());
        assert!(
            plan(line, &json!({}))
                .unwrap()
                .segment
                .interactions
                .is_empty()
        );
    }
    assert!(furniture("你睡了吗").is_none());
    assert!(furniture("睡觉").is_none());
}

#[test]
fn named_seat_requires_available_target_and_never_falls_back() {
    let mut scene = json!({"world_state":"Posture: standing.","runtime_capabilities":
        "- 'Bed sit' (Sit on the edge of the bed) [Available]\n- 'Sofa left_1' (Sofa) [Available]\n- 'Sofa center' (Sofa) [Taken]\n- 'Sofa lie' (Sofa lie) [Available only after: sit]"});
    for (line, id) in [
        ("你能坐在床边吗？", "Bed sit"),
        ("请坐沙发左一吧。", "Sofa left_1"),
        ("/场景 沙发左一", "Sofa left_1"),
    ] {
        assert_eq!(plan(line, &scene).unwrap().segment.interactions, [id]);
    }
    for line in ["坐到沙发上", "躺在沙发上", "/场景 沙发右二"] {
        assert!(plan(line, &scene).unwrap().segment.interactions.is_empty());
    }
    for line in [
        "我坐在床边",
        "别坐床边",
        "如果你坐沙发上",
        "她说坐床边",
        "坐在床边再站起来",
        "想去床边吗",
    ] {
        assert!(plan(line, &scene).is_none());
    }
    scene["sequence_active"] = true.into();
    assert!(
        plan("坐床边", &scene)
            .unwrap()
            .segment
            .interactions
            .is_empty()
    );
}

#[test]
fn studio_native_ambiguous_names_require_exact_target() {
    let scene = json!({"world_state":"Posture: standing.\nNearby items you can interact with: [Cup, Mug, Ghost|op, bad:name, Cup]\nLeft hand: Empty\nRight hand: Empty"});
    let all = rows(&scene);
    assert_eq!(all.len(), 2);
    assert!(
        plan("/道具 拿起 杯子", &scene)
            .unwrap()
            .segment
            .interactions
            .is_empty()
    );
    assert_eq!(
        plan("卡皮，请拿起Mug吧。", &scene)
            .unwrap()
            .segment
            .interactions,
        ["item|take|Mug"]
    );
    assert!(plan("卡皮，不要拿起Mug", &scene).is_none());
}
#[test]
fn studio_native_backpack_hand_and_posture() {
    let mut scene = json!({"world_state":"Posture: standing.\nInventory: [Mint Candy, Note]\nLeft hand: Note\nRight hand: Empty"});
    assert_eq!(
        plan("/道具 右手装备 Mint Candy", &scene)
            .unwrap()
            .segment
            .interactions,
        ["item|equip_right|Mint Candy"]
    );
    assert_eq!(
        plan("/道具 收起左手", &scene).unwrap().segment.interactions,
        ["item|unequip_left|Note"]
    );
    scene["sequence_active"] = json!(true);
    assert!(rows(&scene).iter().all(|r| r.buttons.is_empty()));
    assert!(
        plan("/物品 放回原处 Note", &scene)
            .unwrap()
            .segment
            .interactions
            .is_empty()
    );
}
#[test]
fn studio_native_room_has_to_be_free() {
    let scene = json!({"runtime_rules":" - 'Corner Seat' (corner) [Available]\n - 'Corner Seat' (other) [Taken by player]\n - 'Cupboard' (closed) [Unavailable]\n - 'Blanket' (take) [Available]"});
    assert_eq!(
        rows(&scene)
            .iter()
            .filter(|r| !r.buttons.is_empty())
            .count(),
        1
    );
    assert_eq!(
        plan("/场景 Blanket", &scene).unwrap().segment.interactions,
        ["Blanket"]
    );
    assert!(
        plan("/场景 Corner Seat", &scene)
            .unwrap()
            .segment
            .interactions
            .is_empty()
    );
}
