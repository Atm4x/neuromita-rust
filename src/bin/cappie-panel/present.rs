use crate::view::{Line, Studio, ToolRow};
use neuromita::{
    character::CharacterId,
    panel::{
        model::{ActionRow, Options, Snapshot, Turn, VisionDetail, epoch_ms},
        reference_for,
        roles::Style,
    },
};
use slint::ComponentHandle;
use slint::{ModelRc, VecModel};
use std::time::Duration;

pub fn clock(ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(ms as i64)
        .map(|t| {
            t.with_timezone(&chrono_tz::Asia::Shanghai)
                .format("%H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}
pub fn notice(ui: &Studio, text: &str, error: bool) {
    ui.set_message(text.into());
    ui.set_error(error);
}
pub fn group(ui: &Studio) -> &'static str {
    match (ui.get_page(), ui.get_alternate()) {
        (3, _) => "wear",
        (4, false) => "move",
        (4, true) => "face",
        (5, false) => "item",
        (5, true) => "room",
        (6, _) => "permit",
        _ => "",
    }
}
pub fn catalog(ui: &Studio, s: &Snapshot, who: CharacterId, display: &mut Vec<ActionRow>) {
    let group = group(ui);
    if group.is_empty() {
        return;
    }
    let search = ui.get_search().to_lowercase();
    let query = search.trim();
    let mut total = 0usize;
    let mut items = Vec::new();
    let mut positions = Vec::new();
    let now = ui.get_ready() && ui.get_only_now();
    let reference;
    let scene = if s.connected && s.controls && s.scene.actor == Some(who) {
        &s.scene
    } else {
        reference = reference_for(who);
        &reference
    };
    for r in scene.rows.iter().filter(|r| r.group == group) {
        total += 1;
        if now && r.buttons.is_empty() {
            continue;
        }
        if query.is_empty()
            || format!("{} {} {}", r.title, r.native, r.note)
                .to_lowercase()
                .contains(query)
            || query.parse::<usize>().ok() == Some(total)
        {
            positions.push(total);
            items.push(r.clone());
        }
    }
    ui.set_empty_text(
        if !query.is_empty() {
            "没有匹配项，请换一个关键词。"
        } else if now {
            "当前没有可用操作，可取消「只看可用」查看完整目录。"
        } else if !who.in_native_scene() {
            "游戏主持只参与沙盒对话。"
        } else if group == "wear" && who == CharacterId::Gyaru {
            "请进入辣妹米塔所在的场景，同步她当前的衣柜。"
        } else if !s.controls {
            "进入游戏并同步后，显示当前可用的内容。"
        } else if group == "room" {
            "附近没有游戏回报的场景互动。"
        } else if group == "item" {
            "手上、背包和附近都没有可显示的道具。"
        } else {
            "游戏未回报这个目录，稍后同步一次。"
        }
        .into(),
    );
    ui.set_count(
        if query.is_empty() && !now {
            format!("共 {total} 项")
        } else {
            format!("{} / {total} 项", items.len())
        }
        .into(),
    );
    if *display == items && query.is_empty() && !now {
        return;
    }
    let rows: Vec<_> = items
        .iter()
        .zip(positions)
        .map(|(item, number)| {
            let code = if item.native == item.title {
                ""
            } else {
                item.native.as_str()
            };
            ToolRow {
                number: format!("{number:02}").into(),
                title: item.title.as_str().into(),
                code: code.into(),
                note: item.note.as_str().into(),
                active: item.active,
                chain: item.combinable.is_some(),
                actions: ModelRc::new(VecModel::from(
                    item.buttons
                        .iter()
                        .map(|b| b.title.as_str().into())
                        .collect::<Vec<_>>(),
                )),
            }
        })
        .collect();
    ui.set_tools(ModelRc::new(VecModel::from(rows)));
    *display = items;
}
pub fn settings(ui: &Studio, opt: &Options, dirty: bool, confirm: bool) {
    let chat = &opt.conversation;
    ui.set_home_role(chat.home.index() as i32);
    ui.set_temperature(chat.temperature.into());
    ui.set_temperature_text(format!("{:.1}", f64::from(chat.temperature) / 10.).into());
    ui.set_tokens(chat.tokens as i32);
    ui.set_poll_interval(chat.poll_seconds as i32);
    ui.set_timestamps(chat.time_labels);
    ui.set_automatic(opt.game.automatic);
    ui.set_rounds(opt.game.rounds as i32);
    ui.set_turn_limit(opt.game.turns as i32);
    ui.set_continues(opt.game.continues as i32);
    ui.set_camera(opt.camera);
    ui.set_demand(opt.on_demand);
    ui.set_continuous(opt.continuous);
    ui.set_direct(opt.direct);
    ui.set_seconds(opt.interval as i32);
    ui.set_quality(opt.quality as i32);
    ui.set_vision_detail(opt.vision_detail as i32);
    ui.set_capacity(opt.buffer as i32);
    ui.set_frames(opt.send_frames as i32);
    ui.set_dirty(dirty);
    ui.set_confirm_settings(confirm);
}
pub fn edit(old: &Options, key: &str, step: i32, index: i32) -> Options {
    let mut o = old.clone();
    let delta = step.signum();
    let chat = &mut o.conversation;
    match key {
        "home" => {
            if let Some(id) = CharacterId::from_index(step) {
                chat.home = id
            }
        }
        "style" => {
            if let (Some(id), Some(style)) = (
                CharacterId::from_index(index),
                Style::ALL.get(step as usize),
            ) {
                if *style == Style::Natural {
                    chat.style.remove(&id);
                } else {
                    chat.style.insert(id, *style);
                }
            }
        }
        "timestamps" => chat.time_labels = !chat.time_labels,
        "temperature" => {
            chat.temperature = chat.temperature.saturating_add_signed(delta as i8).min(15)
        }
        "tokens" => {
            chat.tokens = chat
                .tokens
                .saturating_add_signed(delta * 64)
                .clamp(64, 2048)
        }
        "poll" => {
            chat.poll_seconds = chat
                .poll_seconds
                .saturating_add_signed(delta * 5)
                .clamp(5, 60)
        }
        "automatic" => o.game.automatic = !o.game.automatic,
        "rounds" => o.game.rounds = o.game.rounds.saturating_add_signed(delta).clamp(1, 24),
        "turns" => o.game.turns = o.game.turns.saturating_add_signed(delta).clamp(1, 200),
        "continues" => o.game.continues = o.game.continues.saturating_add_signed(delta).min(12),
        "camera" => o.camera = !o.camera,
        "demand" => o.on_demand = !o.on_demand,
        "continuous" => o.continuous = !o.continuous,
        "direct" => o.direct = !o.direct,
        "detail" => {
            o.vision_detail = match (o.vision_detail as i32 + delta).clamp(0, 2) {
                0 => VisionDetail::Brief,
                1 => VisionDetail::Normal,
                _ => VisionDetail::Detailed,
            }
        }
        "interval" => o.interval = o.interval.saturating_add_signed(delta).clamp(1, 60),
        "quality" => o.quality = o.quality.saturating_add_signed(5 * delta).clamp(20, 95),
        "buffer" => o.buffer = o.buffer.saturating_add_signed(delta).clamp(1, 12),
        "frames" => o.send_frames = o.send_frames.saturating_add_signed(delta).clamp(1, 3),
        "defaults" => return Options::default(),
        _ => {}
    }
    o.send_frames = o.send_frames.min(o.buffer);
    o
}
pub fn headline(ui: &Studio, s: &Snapshot, online: bool) {
    let scene = &s.scene;
    ui.set_online(online);
    ui.set_trial(online && s.trial);
    ui.set_tts(online && s.tts);
    ui.set_connected(s.connected);
    ui.set_ready(s.connected && s.controls && scene.actor.is_some());
    ui.set_controllable(ui.get_ready() && scene.actor.is_some_and(CharacterId::in_native_scene));
    ui.set_status(
        if !online {
            "后端未连接"
        } else if !s.connected {
            "未进入游戏"
        } else if !ui.get_ready() {
            "等待场景"
        } else if scene.busy {
            "互动中"
        } else {
            "游戏已同步"
        }
        .into(),
    );
    ui.set_detail(s.detail.as_str().into());
    ui.set_scene_title(
        if ui.get_ready() {
            &scene.actor_name
        } else if s.connected {
            "等待场景"
        } else {
            "等待游戏"
        }
        .into(),
    );
    let mut pieces = vec![];
    if ui.get_ready() {
        if !scene.room.is_empty() {
            pieces.push(scene.room.clone())
        }
        if !scene.pose.is_empty() {
            pieces.push(scene.pose.clone())
        }
        if let Some(d) = scene.distance.filter(|d| d.is_finite() && *d >= 0.0) {
            pieces.push(format!("相距 {d:.1} 米"))
        }
        if scene.busy {
            pieces.push("互动中".to_owned())
        }
        if pieces.is_empty() {
            pieces.push("场景已同步".to_owned())
        }
    } else {
        pieces.push("进入「米塔选择」后自动同步".to_owned())
    }
    ui.set_scene_info(pieces.join("  ·  ").into());
    ui.set_outfit(
        if scene.wardrobe.is_empty() {
            "尚未同步"
        } else {
            &scene.wardrobe
        }
        .into(),
    );
    ui.set_model(
        if !online {
            "等待后端"
        } else {
            s.model.as_str()
        }
        .into(),
    );
    ui.set_camera_enabled(online && s.options.camera);
    ui.set_vision(
        if !online {
            "等待后端"
        } else if !s.options.camera {
            "相机已关闭"
        } else if s.options.direct {
            "对话模型直读"
        } else if s.vision == "gemini" {
            "Gemini 识别"
        } else {
            "视觉已关闭"
        }
        .into(),
    );
    logs(ui, s);
}
pub fn logs(ui: &Studio, s: &Snapshot) {
    let search = if ui.get_page() == 8 {
        ui.get_search().trim().to_lowercase()
    } else {
        String::new()
    };
    let history: Vec<_> = s
        .diagnostics
        .iter()
        .rev()
        .filter_map(|text| {
            let (at, body) = text.split_once('|')?;
            let time = clock(at.parse().ok()?);
            if !body.to_lowercase().contains(&search) && !time.contains(&search) {
                return None;
            }
            Some(Line {
                time: time.into(),
                body: body.into(),
                ..Default::default()
            })
        })
        .collect();
    ui.set_logs(ModelRc::new(VecModel::from(history)));
}
pub fn records(ui: &Studio, messages: &[Turn], who: CharacterId) {
    let needle = ui.get_history_search().trim().to_lowercase();
    let rows = messages
        .iter()
        .filter(|m| {
            m.actor == Some(who)
                && (needle.is_empty()
                    || m.body.to_lowercase().contains(&needle)
                    || m.who.to_lowercase().contains(&needle))
        })
        .map(|m| Line {
            author: m.who.as_str().into(),
            body: m.body.as_str().into(),
            time: Default::default(),
            mine: m.player,
        })
        .collect::<Vec<_>>();
    ui.set_records(ModelRc::new(VecModel::from(rows)));
    scroll(ui);
}
pub fn chat(ui: &Studio, s: &Snapshot, who: CharacterId, since: Option<u64>) {
    ui.set_turns(ModelRc::new(VecModel::from(
        s.chat
            .iter()
            .filter(|t| t.actor == Some(who) && since.is_none_or(|ms| t.time > ms))
            .map(|t| Line {
                time: if s.options.conversation.time_labels {
                    clock(t.time).into()
                } else {
                    Default::default()
                },
                author: t.who.as_str().into(),
                body: t.body.as_str().into(),
                mine: t.player,
            })
            .collect::<Vec<_>>(),
    )));
    if ui.get_page() == 1 && !ui.get_history_open() {
        scroll(ui)
    }
}
pub fn scroll(ui: &Studio) {
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(80), move || {
        if let Some(w) = weak.upgrade() {
            w.invoke_scroll_down();
        }
    })
}
pub fn age(ui: &Studio, last: u64) {
    let elapsed = epoch_ms().saturating_sub(last) / 1000;
    ui.set_sync_age(if !ui.get_ready() {
        "操作需进入游戏场景".into()
    } else if elapsed > 24 {
        "场景已过期，请重新同步".into()
    } else if elapsed < 2 {
        "场景刚刚同步".into()
    } else {
        format!("{elapsed} 秒前同步").into()
    })
}

#[cfg(test)]
#[test]
fn roster_settings_only_change_the_edited_profile_and_clamp_generation() {
    let ghost = CharacterId::Ghost;
    let draft = edit(&Options::default(), "style", 2, ghost.index() as i32);
    assert_eq!(draft.conversation.style_for(ghost), Style::Rich);
    assert_eq!(
        draft.conversation.style_for(CharacterId::Mila),
        Style::Natural
    );
    let mut d = edit(&draft, "home", CharacterId::Creepy.index() as i32, 0);
    for _ in 0..33 {
        d = edit(&d, "temperature", -1, 0);
        d = edit(&d, "tokens", 1, 0);
        d = edit(&d, "poll", -1, 0);
    }
    d.validate().unwrap();
    let c = &d.conversation;
    assert_eq!(
        (c.temperature, c.tokens, c.poll_seconds, c.home),
        (0, 2048, 5, CharacterId::Creepy)
    );
    assert_eq!(
        edit(&d, "style", 0, ghost.index() as i32)
            .conversation
            .style
            .len(),
        0
    );
}
