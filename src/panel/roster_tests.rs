use super::{combo::Combination, model::*, reference_for, roles};
use crate::{
    character::CharacterId::{self, *},
    generation::cappie,
};
use serde_json::json;

#[test]
fn roster_spoken_names_are_not_storage_ids_or_foreign_commands() {
    for (actor, text, expected) in [
        (Gyaru, "辣妹，摸摸脸", "摸摸脸"),
        (Sleepy, "困困米塔，请起身", "请起身"),
        (Creepy, "诡异米塔！能陪我看看吗？", "能陪我看看吗？"),
        (Kind, "/换装 米拉装", "/换装 米拉装"),
        (ShortHair, "/换装 MilaMainClothes", "/换装 MilaMainClothes"),
        (Ghost, "Kindness is wonderful", "Kindness is wonderful"),
    ] {
        assert_eq!(roles::address(actor, text), Some(expected));
    }
    for text in [
        "短发的米塔请过来抱抱",
        "/许可 摸摸卡皮的脸",
        "抱起辣妹米塔吧",
        "MiLa请挥手",
        "幽灵米塔，站起来",
    ] {
        assert_eq!(roles::address(Sleepy, text), None);
    }
    assert!(CharacterId::parse("辣妹").is_none());
    assert!(CharacterId::parse("11").is_none());
}
#[test]
fn roster_offline_reference_is_typed_and_non_executable() {
    for p in roles::catalog() {
        let scene = reference_for(p.id);
        assert!(scene.actor.is_none());
        assert!(
            scene
                .rows
                .iter()
                .all(|r| r.buttons.is_empty() && r.combinable.is_none())
        );
        assert_eq!(
            scene.rows.iter().filter(|r| r.group == "wear").count(),
            if p.id == Cappie { 37 } else { 0 }
        );
        assert_eq!(
            scene.rows.iter().filter(|r| r.group == "permit").count(),
            match p.id {
                Cappie => 9,
                GameMaster => 0,
                _ => 7,
            }
        );
        if p.native {
            assert_eq!(CharacterId::native(p.id.wire()), Some(p.id));
        } else {
            assert!(scene.rows.is_empty());
        }
    }
    assert_eq!(actor_code(9), None);
    assert_eq!(actor_code(11), Some(Gyaru));
}
fn sample(actor: CharacterId) -> (serde_json::Value, Snapshot) {
    let context = json!({
        "world_state":"Posture: standing.\nFace/Eye controls v4\nSet emotion: use \"emotions\": [\"smile\"].\nCurrent outfit:\n- outfit: base\n- variant: none",
        "runtime_static_catalog":"--- ANIMATION PROTOCOL ---\nAvailable NAMEs:\n- 'Mita Click_2': snap\n- 'northern_soul_spin': spin\n- 'Mita HandsDance': dance\n- 'Mita FingersGesture': Unavailable\n--- WARDROBE ---\nAvailable Outfits. Copy IDs exactly.\n- base: default\n- SchoolClothes: wardrobe (variants: black — school)\nExamples: none\nWinterLapin: winter",
    });
    let s = Snapshot {
        scene: cappie::desktop::view(Some(actor), &context),
        controls: true,
        connected: true,
        ..Default::default()
    };
    (context, s)
}
fn row<'a>(s: &'a Snapshot, name: &str) -> &'a ActionRow {
    s.scene.rows.iter().find(|r| r.title == name).unwrap()
}
#[test]
fn roster_creepy_face_and_two_registered_motions_roundtrip() {
    let (context, s) = sample(Creepy);
    let mut plan = Combination::default();
    for name in ["打响指", "转圈", "得意"] {
        plan.add(&s, row(&s, name)).unwrap();
    }
    assert_eq!(plan.text(), "/表情 得意+/动作 打响指>转圈");
    assert!(plan.add(&s, row(&s, "摆手舞")).is_err());
    let runtime = cappie::scene_for(Creepy, &context);
    let act = cappie::direct(&plan.text(), &runtime).unwrap();
    assert_eq!(
        act.segment.animations,
        ["Mita Click_2", "northern_soul_spin"]
    );
    assert_eq!(act.segment.emotions, ["smug"]);
    assert!(cappie::available(Sleepy, Some(&runtime)).is_empty());
    plan.undo();
    assert_eq!(plan.text(), "/表情 得意+/动作 打响指");
    assert!(!plan.validate(&sample(Kind).1));
    assert!(plan.text().is_empty());
}
#[test]
fn roster_combo_does_not_mix_interactions_or_outdated_steps() {
    let (ctx, mut s) = sample(Ghost);
    let mut plan = Combination::default();
    for name in ["手指舞", "公主抱", "原装"] {
        assert!(plan.add(&s, row(&s, name)).is_err());
    }
    for name in ["摆手舞", "黑色校服", "惊讶"] {
        plan.add(&s, row(&s, name)).unwrap();
    }
    assert_eq!(plan.text(), "/表情 惊讶+/换装 黑色校服>摆手舞");
    let runtime = cappie::scene_for(Ghost, &ctx);
    let action = cappie::direct(&plan.text(), &runtime).unwrap();
    assert_eq!(action.segment.clothes, ["SchoolClothes, black"]);
    assert_eq!(action.segment.emotions, ["surprise"]);
    assert_eq!(action.segment.animations, ["Mita HandsDance"]);
    s.scene.rows.retain(|row| row.title != "黑色校服");
    assert!(!plan.validate(&s));
    assert!(plan.text().is_empty());
}
#[test]
fn roster_game_settings_preserve_silence_and_bounds() {
    let opt = Options::default();
    let mut local = serde_json::to_value(&opt).unwrap();
    let obj = local.as_object_mut().unwrap();
    obj.remove("game");
    obj.remove("conversation");
    let mut opt: Options = serde_json::from_value(local).unwrap();
    assert_eq!(opt.game, GameDialogue::default());
    opt.game = GameDialogue {
        automatic: false,
        rounds: 24,
        turns: 200,
        continues: 0,
    };
    opt.validate().unwrap();
    let packet = super::operations::settings(&opt, json!(301), false);
    let live = &packet["body"]["settings"];
    assert_eq!(live["MITA_DIALOGUE_AUTO"], false);
    assert_eq!(live["DIALOGUE_AUTO_ROUNDS"], 24);
    assert_eq!(live["DIALOGUE_MAX_CHAIN_TURNS"], 200);
    assert_eq!(live["DIALOGUE_MAX_CONTINUES"], 0);
    assert_eq!(live["VOICE_ON"], false);
    assert_eq!(live["MIC_ACTIVE"], false);
    assert!(!opt.game.increases(&GameDialogue::default()));
    opt.game.automatic = true;
    assert!(opt.game.increases(&GameDialogue::default()));
    opt.game.continues = 13;
    assert!(opt.validate().is_err());
}
#[test]
fn roster_same_names_cannot_enable_ineligible_clothes() {
    let mut context = sample(Gyaru).0;
    context["runtime_static_catalog"] = json!(
        "Available Outfits. Copy IDs exactly.\n- TrueSelf: restricted\n- SchoolClothes: school\nExamples: none\nRubyHeart: red\nCurrently wearing: RubyHeart."
    );
    let crazy = cappie::desktop::view(Some(Crazy), &context);
    let sleepy = cappie::desktop::view(Some(Sleepy), &context);
    assert_eq!(crazy.wardrobe, "绯心蔷薇");
    assert_eq!(sleepy.wardrobe, "原装");
    for (view, count) in [
        (crazy, 2),
        (sleepy, 1),
        (cappie::desktop::view(Some(Gyaru), &context), 0),
    ] {
        assert_eq!(
            view.rows.iter().filter(|r| r.group == "wear").count(),
            count
        );
        assert!(!view.rows.iter().any(|r| r.native == "TrueSelf"));
    }
}
