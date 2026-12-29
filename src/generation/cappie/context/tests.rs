use super::*;
use crate::{
    character::CharacterId::{Cappie, Kind},
    generation::cappie::{self, available, presentation, wardrobe, wardrobe_rule},
};
use serde_json::Value;

fn rich() -> GameRuntimeContext {
    let mut catalog = "Face/Eye controls v4\nface_params: \"Shy\" \"ClearBlush\" \"GlassesOn\"\n--- ANIMATION PROTOCOL ---\n- 'Mita Hello': Available\n- 'Mita Click_2': Available\n- 'Mita Cheerful': Available\n--- WARDROBE ---\nAvailable Outfits. Copy IDs exactly.\n- base: original\n- SchoolClothes: school (variants: blue — sky)\n".to_string();
    for n in 0..31 {
        catalog.push_str(&format!("- SummerTest_{n}: synthetic\n"));
    }
    catalog.push_str("Examples: none\nCatMelody: cat.\nCurrently wearing: CatMelody.");
    let mut scene = cappie::player_scene(
        &json!({"worldMita":"home","worldPlayer":"home","roomMita":2,"roomPlayer":2,"distance":1.75,
        "world_state":"Posture: standing.\n- outfit: MainClothes","runtime_static_catalog":catalog}),
    );
    scene.world.insert(
        "道具与手持物".into(),
        json!("左手 魔方，右手 空。背包 蓝色玻璃球、小熊。附近 棋盘。"),
    );
    scene
}
fn project(scene: &GameRuntimeContext) -> Value {
    serde_json::from_str(&snapshot(scene)).unwrap()
}
#[test]
fn outfit_selection_keeps_the_model_line_and_uses_only_the_current_index() {
    for line in [
        "我已经换好了！",
        "穿上啦，你看！",
        "换好咯。",
        "我现在穿的是校服。",
    ] {
        for wear in [0, 2] {
            let raw = json!({"wear":wear,"line":line}).to_string();
            let mut response = chosen_outfit(&raw, 2);
            assert_eq!(response.starts_with("[[wear:"), wear == 2);
            let action =
                presentation(&mut response, &[], &["base".into(), "SchoolClothes".into()]).1;
            assert_eq!(action.as_deref(), (wear == 2).then_some("SchoolClothes"));
            assert_eq!(response, line);
        }
    }
    assert_eq!(
        chosen_outfit(r#"{"wear":2,"line":"等等，我试试这件！"}"#, 2),
        "[[wear:2]] 等等，我试试这件！"
    );
}

#[test]
fn wardrobe_delegation_and_named_change_require_current_choices() {
    let mut rt = rich();
    focus(&mut rt, "看来不行，你换件衣服吧，自己选", None);
    assert!(rt.native.focus.unwrap().choose_outfit);
    let named = cappie::direct("换那件猫咪乐章吧", &rt).unwrap();
    assert_eq!(named.segment.clothes, ["CatMelody"]);
    focus(&mut rt, "你自己选一件吧", None);
    assert!(!rt.native.focus.unwrap().choose_outfit);
    focus(&mut rt, "你能换一件衣服吗？", None);
    for text in ["你自己选一件吧", "行吧，你换吧"] {
        let previous = rt.native.focus;
        focus(&mut rt, text, previous);
        assert!(rt.native.focus.unwrap().choose_outfit);
        assert!(available(Cappie, Some(&rt)).is_empty());
        assert!(wardrobe_rule(&rt).contains("2=校服"));
        let mut line = chosen_outfit(r#"{"wear":2,"line":"那就校服吧！"}"#, 35);
        assert_eq!(
            presentation(&mut line, &[], &wardrobe(Cappie, Some(&rt)))
                .1
                .as_deref(),
            Some("SchoolClothes")
        );
    }
    for raw in [
        r#"{"wear":36,"line":"好。"}"#,
        r#"{"wear":0,"line":"不换。"}"#,
        r#"{"wear":2,"line":"[[wear:1]]"}"#,
        "换好了。",
    ] {
        assert!(!chosen_outfit(raw, 35).contains("[["), "{raw}");
    }
    let scene = cappie::player_scene(
        &json!({"world_state":"Posture: standing.","runtime_static_catalog":"Available Outfits.\n- base: default\n- WinterLapin: test"}),
    );
    assert_eq!(
        cappie::direct("现在换上兔女郎吧", &scene)
            .unwrap()
            .segment
            .clothes,
        ["WinterLapin"]
    );
    for s in [
        "不要换上兔女郎",
        "换上兔女郎？",
        "换上不存在的衣服",
        "换上兔女郎再跳舞",
        "我说过换上兔女郎吧",
    ] {
        assert!(
            cappie::direct(s, &scene).is_none_or(|d| d.segment.clothes.is_empty()),
            "{s}"
        );
    }
}

#[test]
fn reli28_idle_reduces_only_game_payload_preserving_current_observation() {
    let mut rt = rich();
    assert_eq!(wardrobe(Cappie, Some(&rt)).len(), 35);
    let before = rt.render();
    let all = available(Cappie, Some(&rt));
    let original = before.len() + wardrobe_rule(&rt).len() + cappie::instruction(&all).len();
    focus(&mut rt, "我想告诉你一件事，今天路过了小时候的书店。", None);
    let trimmed = available(Cappie, Some(&rt));
    let short = snapshot(&rt).len() + wardrobe_rule(&rt).len() + brief(&trimmed, false).len();
    println!(
        "RELI28_GAME_BYTES original={original} compact={short} cues_before={} cues_after={}",
        all.len(),
        trimmed.len()
    );
    assert!(short * 2 < original);
    assert_eq!(before, rt.render());
    let game = project(&rt);
    assert_eq!(game["world"]["当前服装"], "猫咪乐章");
    assert_eq!(game["world"]["卡皮当前姿势"], "站着");
    assert!(game["world"].get("玩家与卡皮距离_米").is_none());
    assert!(game["world"].get("远近").is_none());
    assert_eq!(rt.world["玩家与卡皮距离_米"], 1.75);
    assert!(game.get("capabilities").is_none());
    for name in ["衣柜", "换装选项", "道具与手持物"] {
        assert!(game["world"].get(name).is_none());
    }
    assert!(trimmed.iter().any(|g| g.key == "smile"));
    assert!(trimmed.iter().all(|g| g.facial()));
    assert!(wardrobe(Cappie, Some(&rt)).is_empty());
    let mut stale = "[[wear:2>wave]] 时间过得真快啊。".to_string();
    assert_eq!(presentation(&mut stale, &trimmed, &[]), (vec![], None));
    assert_eq!(stale, "时间过得真快啊。");
}

#[test]
fn lens_view_does_not_describe_the_camera_owners_clothes_as_the_player() {
    let mut rt = rich();
    rt.native.camera = Some("test-frame".into());
    focus(&mut rt, "你现在能看见吗？", None);
    let shown = snapshot(&rt);
    for field in ["当前服装", "当前姿势", "距离_米", "远近", "test-frame"] {
        assert!(!shown.contains(field));
    }
    assert_eq!(rt.world["当前服装"], "猫咪乐章");
}

#[test]
fn lens_distance_is_requested_for_this_turn_only() {
    let mut rt = rich();
    for question in [
        "我离你有多远？",
        "我们现在相距几米",
        "你跟我的距离是多少？",
        "现在离得近吗？",
    ] {
        focus(&mut rt, question, None);
        assert_eq!(project(&rt)["world"]["玩家与卡皮距离_米"], 1.75);
    }
    for text in [
        "接着聊吧",
        "别再说我们距离多少米了",
        "这首歌有点距离感",
        "看看我穿了什么",
        "抱一下好吗？",
    ] {
        let previous = rt.native.focus;
        focus(&mut rt, text, previous);
        assert!(!snapshot(&rt).contains("距离_米"));
        assert!(!snapshot(&rt).contains("远近"));
    }
    let mut away =
        cappie::player_scene(&json!({"worldPlayer":"outside","worldMita":"home","distance":1.25}));
    focus(&mut away, "早啊", None);
    assert!(snapshot(&away).contains("不同世界"));
    assert!(!snapshot(&away).contains("距离"));
    focus(&mut away, "我们相距多远？", None);
    assert!(snapshot(&away).contains("距离未知"));
    assert!(!snapshot(&away).contains("距离_米"));
}

#[test]
fn reli28_current_outfit_and_catalog_question_do_not_enable_clothes_changes() {
    let mut rt = rich();
    focus(&mut rt, "你现在穿的是什么呀？", None);
    assert!(!snapshot(&rt).contains("SummerTest_"));
    assert!(wardrobe(Cappie, Some(&rt)).is_empty());
    let mut list = rich();
    focus(&mut list, "衣柜里能看到哪些款式？", rt.native.focus);
    let world = &project(&list)["world"];
    assert_eq!(world["衣柜"].as_array().unwrap().len(), 35);
    assert!(world.get("换装选项").is_none());
    assert!(wardrobe_rule(&list).is_empty());
    let mut follow = rich();
    focus(&mut follow, "就蓝色的，试试吧。", list.native.focus);
    let mapping = wardrobe_rule(&follow);
    assert_eq!(mapping.matches("=蓝色校服").count(), 1);
    assert!(!mapping.contains("SchoolClothes"));
    assert!(!snapshot(&follow).contains("SummerTest_"));
    assert_eq!(wardrobe(Cappie, Some(&follow))[2], "SchoolClothes, blue");
    assert!(wardrobe(Kind, Some(&follow)).is_empty());
    assert!(available(Kind, Some(&follow)).is_empty());
}

#[test]
fn reli28_gesture_chain_combining_costume_retains_indices_and_only_current_clips() {
    let mut rt = rich();
    focus(&mut rt, "换回刚才那套蓝色校服，接着打响指。", None);
    let gestures = available(Cappie, Some(&rt));
    let outfits = wardrobe(Cappie, Some(&rt));
    let mut reply = "[[wear:3>snap]] 你听！".to_owned();
    let (motions, choice) = presentation(&mut reply, &gestures, &outfits);
    assert_eq!(choice.as_deref(), Some("SchoolClothes, blue"));
    assert_eq!(motions[0].clip(), "Mita Click_2");
    assert!(wardrobe_rule(&rt).contains("[[wear:3]]=蓝色校服"));
    assert_eq!(reply, "你听！");
    let mut missing = "[[wear:3>jump]] 想到个点子。".to_owned();
    assert_eq!(
        presentation(&mut missing, &gestures, &outfits),
        (vec![], None)
    );
}

#[test]
fn reli28_named_item_focus_does_not_bring_back_an_old_wardrobe_or_movements() {
    let mut rt = rich();
    focus(&mut rt, "魔方的几个面是相邻的呀？", None);
    assert!(snapshot(&rt).contains("蓝色玻璃球"));
    assert!(wardrobe_rule(&rt).is_empty());
    assert!(available(Cappie, Some(&rt)).iter().all(|g| g.facial()));
    let mut next = rich();
    focus(&mut next, "第一个问题已经有答案了。", rt.native.focus);
    assert!(!snapshot(&next).contains("蓝色玻璃球"));
    assert!(wardrobe(Cappie, Some(&next)).is_empty());
}

#[test]
fn reli28_projection_keeps_busy_catalog_read_only_and_local_responses_local() {
    let mut rt = cappie::player_scene(
        &json!({"world_state":"Posture: sitting.\nPrimary action: world interaction is active.",
        "runtime_static_catalog":"Available Outfits. Copy IDs exactly.\n- base: original\n- SchoolClothes: school"}),
    );
    focus(&mut rt, "换好校服再鼓掌", None);
    assert!(wardrobe(Cappie, Some(&rt)).is_empty());
    assert!(wardrobe_rule(&rt).contains("无法换装"));
    assert_eq!(project(&rt)["world"]["衣柜"][1], "校服");
    let mut local = rich();
    local.native.local_reply = Some("本地".into());
    focus(&mut local, "/场景", None);
    assert!(local.native.focus.is_none());
    assert_eq!(snapshot(&local), local.render());
}

#[test]
fn relayed28_ordinary_object_phrases_and_catalog_questions_stay_separate() {
    let mut first = rich();
    focus(&mut first, "书包里的那件小礼物究竟是什么？", None);
    assert!(wardrobe(Cappie, Some(&first)).is_empty());
    let mut next = rich();
    focus(&mut next, "衣柜里有什么新款吗？", first.native.focus);
    let frame = project(&next);
    assert!(frame["world"].get("道具与手持物").is_none());
    assert!(frame["world"].get("衣柜").is_some());
}
