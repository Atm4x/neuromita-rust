use super::{
    album::Album,
    camera::Camera,
    present::{self, notice},
    presets::Editor,
    reading, roster,
    view::Studio,
    worker::{self, Event, Job, Launch},
};
use neuromita::{
    character::CharacterId,
    panel::{
        combo::Combination,
        model::{ActionRow, Options, Query, Reply, Snapshot, Turn, epoch_ms},
        reference,
    },
};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::mpsc::{self, Receiver, Sender},
    time::Duration,
};
use uuid::Uuid;
mod recall;
mod speech;

struct App {
    voice: Option<neuromita::panel::speech::View>,
    book: Option<neuromita::panel::recall::Book>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    current: Option<Uuid>,
    snapshot: Snapshot,
    visible: Vec<ActionRow>,
    config: Options,
    sandbox: CharacterId,
    draft_trial: Option<Uuid>,
    main_drafts: BTreeMap<(CharacterId, bool), String>,
    drafts: BTreeMap<(CharacterId, bool), String>,
    editor: Editor,
    history: Vec<Turn>,
    history_seq: u64,
    cleared: BTreeMap<CharacterId, u64>,
    album: Album,
    combo: Combination,
    camera: Camera,
    subscribed: bool,
    initialize: bool,
    start_fresh: bool,
    poll_active: bool,
    lens_active: bool,
    next_poll: u64,
    next_sync: u64,
    next_lens: u64,
    seen: u64,
    after_game: u64,
    failed_polls: u32,
    last_sync_error: String,
}

pub(super) fn preview_speech(ui: &Studio, v: neuromita::panel::speech::View) {
    App::new(ui).show_speech(ui, v);
}
pub(super) fn preview_recall(ui: &Studio, book: neuromita::panel::recall::Book) {
    let mut app = App::new(ui);
    app.show_book(ui, book, false);
}

impl App {
    fn new(ui: &Studio) -> Self {
        let (tx, rx) = mpsc::channel();
        let snapshot = Snapshot {
            scene: reference(),
            ..Default::default()
        };
        present::headline(ui, &snapshot, false);
        present::age(ui, 0);
        present::settings(ui, &snapshot.options, false, false);
        let sandbox = snapshot.options.conversation.home;
        reading::init(ui);
        roster::profiles(ui, &snapshot, sandbox, &snapshot.options);
        roster::info(ui, &snapshot, sandbox);
        ui.set_selected_person(sandbox.index() as i32);
        ui.set_edit_person(sandbox.index() as i32);
        Self {
            book: None,
            voice: None,
            tx,
            rx,
            current: None,
            snapshot,
            visible: Vec::new(),
            config: Options::default(),
            sandbox,
            draft_trial: None,
            main_drafts: BTreeMap::new(),
            drafts: BTreeMap::new(),
            editor: Editor::default(),
            history: Vec::new(),
            history_seq: 0,
            cleared: BTreeMap::new(),
            album: Album::default(),
            combo: Combination::default(),
            camera: Camera::default(),
            subscribed: false,
            initialize: true,
            start_fresh: false,
            poll_active: false,
            lens_active: false,
            next_poll: 0,
            next_sync: 0,
            next_lens: 0,
            seen: 0,
            after_game: 0,
            failed_polls: 0,
            last_sync_error: String::new(),
        }
    }
    fn actor(&self) -> CharacterId {
        roster::actor(&self.snapshot, self.sandbox)
    }
    fn close_history(&mut self, ui: &Studio) {
        self.history_seq = self.history_seq.wrapping_add(1);
        self.history.clear();
        ui.set_history_open(false);
        ui.set_history_loading(false);
        ui.set_history_search("".into());
        ui.set_records(Default::default());
    }
    fn history_request(&mut self, ui: &Studio) {
        if !ui.get_online() || ui.get_history_loading() {
            return;
        }
        let who = self.actor();
        self.history_seq = self.history_seq.wrapping_add(1);
        ui.set_history_open(true);
        ui.set_history_loading(true);
        notice(ui, "", false);
        self.dispatch(Job::History(who, self.history_seq), Query::History { who });
    }
    fn chat_action(&mut self, ui: &Studio, code: &str) {
        let who = self.actor();
        match code {
            "history" if ui.get_history_open() => {
                self.close_history(ui);
                present::scroll(ui);
            }
            "history" => self.history_request(ui),
            "filter" => present::records(ui, &self.history, who),
            "refresh" if ui.get_history_open() => self.history_request(ui),
            "refresh" => {
                self.cleared.remove(&who);
                present::chat(ui, &self.snapshot, who, None);
                self.next_poll = 0;
            }
            "clear" => {
                if let Some(last) = self.snapshot.chat.iter().rfind(|m| m.actor == Some(who)) {
                    self.cleared.insert(who, last.time);
                    present::chat(ui, &self.snapshot, who, Some(last.time));
                }
            }
            "settings" => {
                self.tab(ui, 0);
                self.navigate(ui, 7);
            }
            _ => {}
        }
    }
    fn tab(&mut self, ui: &Studio, index: i32) {
        if !(0..=6).contains(&index) {
            return;
        }
        if ui.get_pref_tab() == 0 && index != 0 {
            self.editor.leave(ui);
        }
        if ui.get_page() == 7 && index == 0 && ui.get_pref_tab() != 0 {
            self.editor.open(ui);
        }
        ui.set_pref_tab(index);
        if index == 6 {
            self.speech(ui, "open", 0);
        }
        if index == 5 {
            self.recall(ui, "open", 0, 0);
        }
    }
    fn api(&mut self, ui: &Studio, code: &str, index: i32) {
        if let Some(revision) = self.editor.action(ui, code, index) {
            ui.set_busy(true);
            self.dispatch(
                Job::ReloadPresets(revision),
                Query::ReloadPresets { revision },
            );
        }
    }
    fn remember(&mut self, ui: &Studio, next: (CharacterId, bool)) {
        let old = (self.actor(), self.snapshot.connected);
        if old == next {
            return;
        }
        let draft = ui.get_draft().to_string();
        if !draft.is_empty() {
            self.drafts.insert(old, draft);
        }
        ui.set_draft(self.drafts.remove(&next).unwrap_or_default().into());
        if matches!(ui.get_page(), 3..=6) {
            ui.set_search("".into());
        }
        self.close_history(ui);
    }
    fn target(&mut self, ui: &Studio, index: i32) {
        if ui.get_busy() || ui.get_service_busy() || ui.get_syncing() {
            return;
        }
        let selected = CharacterId::from_index(index);
        if index != -1 && selected.is_none() {
            return;
        }
        if self.snapshot.connected {
            if selected
                .is_some_and(|id| !id.in_native_scene() || !self.snapshot.actors.contains(&id))
            {
                notice(ui, "只能指定已入场的角色，请先同步场景。", true);
                return;
            }
            if selected == self.snapshot.pinned && self.snapshot.controls {
                self.navigate(ui, 1);
                return;
            }
            self.leave(ui);
            ui.set_busy(true);
            notice(ui, "正在向游戏核对角色…", false);
            self.dispatch(Job::Target(selected), Query::Target { who: selected });
        } else if let Some(who) = selected {
            self.remember(ui, (who, false));
            self.sandbox = who;
            roster::profiles(ui, &self.snapshot, who, &self.config);
            roster::info(ui, &self.snapshot, who);
            present::chat(ui, &self.snapshot, who, self.cleared.get(&who).copied());
            self.navigate(ui, 1);
            notice(ui, "已切换沙盒对话对象。", false);
        }
    }
    fn insert(&mut self, ui: &Studio, cmd: &str) {
        if !ui.get_draft().is_empty() {
            notice(ui, "当前有未发送的草稿，已保留。", true);
            return;
        }
        self.navigate(ui, 1);
        ui.set_draft(cmd.into());
        notice(ui, "已填入输入框，尚未发送。", false);
    }
    fn compose(&mut self, ui: &Studio, what: &str) {
        match what {
            "toggle" => {
                ui.set_composing(!ui.get_composing());
                self.combo.clear();
            }
            "undo" => self.combo.undo(),
            "clear" => self.combo.clear(),
            "insert" if ui.get_composing() && self.combo.validate(&self.snapshot) => {
                let plan = self.combo.text();
                if plan.is_empty() {
                    return;
                }
                self.insert(ui, &plan);
            }
            _ => {}
        }
        ui.set_combination(self.combo.text().into());
    }
    fn dispatch(&self, job: Job, query: Query) {
        worker::spawn(self.tx.clone(), job, Some(query), self.current);
    }
    fn launch(&mut self, ui: &Studio, cmd: Launch) {
        if ui.get_service_busy()
            || ui.get_busy()
            || (self.snapshot.connected && cmd != Launch::Check)
        {
            return;
        }
        if matches!(cmd, Launch::Fresh | Launch::Normal) && (ui.get_dirty() || ui.get_sending()) {
            notice(ui, "请先保存设置或等回复结束，再切换存档。", true);
            return;
        }
        ui.set_service_busy(true);
        notice(
            ui,
            match cmd {
                Launch::Check => "正在检查本地文件与预设…",
                Launch::Fresh => "正在新建空白测试档，保留正式进度…",
                Launch::Normal => "正在恢复正式档…",
                Launch::Start => "正在连接 F 盘后端…",
                Launch::Game => "正在启动游戏，请稍等…",
                Launch::Stop => "正在检查游戏连接并关闭后端…",
            },
            false,
        );
        worker::spawn(self.tx.clone(), Job::Launch(cmd), None, self.current);
    }
    fn sync(&mut self, ui: &Studio, user: bool) {
        if !self.snapshot.connected || ui.get_syncing() || ui.get_busy() {
            return;
        }
        ui.set_syncing(true);
        self.next_sync =
            epoch_ms() + u64::from(self.snapshot.options.conversation.poll_seconds) * 1000;
        self.dispatch(Job::Sync(user), Query::Sync);
    }
    fn send(&mut self, ui: &Studio, command: Option<String>) {
        if command.is_none() && (ui.get_page() != 1 || ui.get_history_open() || ui.get_inspecting())
        {
            return;
        }
        if !ui.get_online() || ui.get_busy() || ui.get_service_busy() || ui.get_syncing() {
            return;
        }
        let input = ui.get_draft().to_string();
        let text = command.as_deref().unwrap_or(&input).trim().to_owned();
        if text.is_empty() || text.encode_utf16().count() > 1500 {
            notice(ui, "请输入 1 至 1500 字的内容。", true);
            return;
        }
        let live = self.snapshot.connected;
        let query = if live {
            let Some(who) = self.snapshot.scene.actor else {
                self.sync(ui, true);
                return;
            };
            if !ui.get_ready() || epoch_ms().saturating_sub(self.seen) > 24_000 {
                notice(ui, "正在刷新场景。请确认目标后再操作。", true);
                self.sync(ui, true);
                return;
            }
            Query::Submit { who, text }
        } else {
            if command.is_some() || text.starts_with('/') {
                notice(ui, "请进入游戏并同步场景后再用指令。", true);
                return;
            }
            Query::Sandbox {
                who: self.sandbox,
                text,
            }
        };
        ui.set_busy(true);
        ui.set_sending(command.is_none());
        notice(
            ui,
            if live {
                "正在交给游戏…"
            } else {
                "正在等待角色回复…"
            },
            false,
        );
        self.dispatch(
            Job::Send(command.is_none().then_some((self.actor(), live, input))),
            query,
        );
    }
    fn option(&mut self, ui: &Studio, key: &str, step: i32) {
        if !ui.get_online() || ui.get_busy() {
            return;
        }
        let old = &self.snapshot.options;
        if key == "apply" {
            let new_frames =
                self.config.camera && self.config.continuous && !(old.camera && old.continuous);
            let more_dialogue = self.config.game.increases(&old.game);
            if (new_frames || more_dialogue) && !ui.get_confirm_settings() {
                ui.set_confirm_text(
                    match (new_frames, more_dialogue) {
                        (true, true) => {
                            "将开启连续采集并增加自动对话，画面可能随对话发给模型，费用会增加。"
                        }
                        (true, false) => "游戏会定时采集角色视角，随对话发给模型，可能增加用量。",
                        _ => "自动对话次数可能增加，产生额外的模型费用。请核对轮数和上限。",
                    }
                    .into(),
                );
                ui.set_confirm_settings(true);
                return;
            }
            ui.set_confirm_settings(false);
            ui.set_busy(true);
            self.dispatch(
                Job::Apply(self.config.clone()),
                Query::Options {
                    settings: self.config.clone(),
                },
            );
            return;
        }
        self.config = if key == "discard" {
            old.clone()
        } else {
            present::edit(&self.config, key, step, ui.get_edit_person())
        };
        present::settings(ui, &self.config, self.config != *old, false);
        roster::profiles(ui, &self.snapshot, self.actor(), &self.config);
    }
    fn camera_owner(&self, ui: &Studio) -> Option<CharacterId> {
        (ui.get_page() == 2 && ui.get_ready() && ui.get_camera_enabled())
            .then_some(self.snapshot.scene.actor)
            .flatten()
    }
    fn leave(&mut self, ui: &Studio) {
        self.camera.clear(ui);
        if self.subscribed && self.current.is_some() {
            self.dispatch(
                Job::Leave,
                Query::Lens {
                    last: String::new(),
                    subscribe: false,
                },
            );
        }
        self.subscribed = false;
        self.next_lens = 0;
    }
    fn photo(&mut self, ui: &Studio, action: &str) {
        let Some(actor) = self.camera_owner(ui) else {
            return;
        };
        if ui.get_busy() {
            return;
        }
        if let Some(q) = self.camera.control(ui, action, actor) {
            ui.set_busy(true);
            ui.set_identifying(true);
            notice(ui, "正在识别定格画面，仅请求一次。", false);
            self.dispatch(Job::Identify(self.camera.generation), q);
        }
    }
    fn update(&mut self, ui: &Studio, s: Snapshot, instance: Uuid) {
        let now = epoch_ms();
        let changed = self.current != Some(instance);
        if !changed && s.seq < self.snapshot.seq {
            return;
        }
        if changed {
            self.close_history(ui);
            self.cleared.clear();
        }
        let selected = if changed
            && self.current.is_none()
            && self.sandbox == self.snapshot.options.conversation.home
        {
            s.options.conversation.home
        } else {
            self.sandbox
        };
        let who = roster::actor(&s, selected);
        let different = self.actor() != who || self.snapshot.connected != s.connected;
        let invalid = !self.combo.validate(&s);
        if changed || different || invalid || !s.controls {
            self.combo.clear();
            ui.set_composing(false);
            ui.set_combination("".into());
            if invalid {
                notice(ui, "组合中有项目已不可用，已清空本次组合。", false);
            }
            if changed || different || !s.controls {
                ui.set_only_now(false);
            }
        }
        let profiles_changed = changed
            || different
            || self.snapshot.actors != s.actors
            || self.snapshot.activity != s.activity
            || self.snapshot.chat.len() != s.chat.len()
            || self.snapshot.scene.busy != s.scene.busy
            || self.snapshot.scene.rows != s.scene.rows
            || self.snapshot.primary != s.primary
            || self.snapshot.pinned != s.pinned
            || self.snapshot.controls != s.controls
            || self.snapshot.options != s.options;
        let trial = s.trial.then_some(instance);
        if self.draft_trial != trial {
            if self.draft_trial.is_none() {
                if !ui.get_draft().is_empty() {
                    self.drafts.insert(
                        (self.actor(), self.snapshot.connected),
                        ui.get_draft().to_string(),
                    );
                }
                self.main_drafts = std::mem::take(&mut self.drafts);
            }
            self.drafts = if trial.is_none() {
                std::mem::take(&mut self.main_drafts)
            } else {
                BTreeMap::new()
            };
            self.draft_trial = trial;
            ui.set_inspecting(s.trial);
            ui.set_draft(
                self.drafts
                    .remove(&(who, s.connected))
                    .unwrap_or_default()
                    .into(),
            );
        } else {
            self.remember(ui, (who, s.connected));
        }
        self.sandbox = selected;
        if changed || different {
            ui.set_selected_person(who.index() as i32);
            if ui.get_page() != 7 {
                ui.set_edit_person(who.index() as i32);
            }
        }
        let attached = changed || self.snapshot.connected != s.connected;
        if changed
            || self.snapshot.primary != s.primary
            || self.snapshot.scene.actor != s.scene.actor
            || self.snapshot.options != s.options
            || self.snapshot.controls != s.controls
        {
            self.leave(ui);
        }
        if !s.connected || !s.controls {
            self.seen = 0;
        } else {
            self.seen = now.saturating_sub(s.scene.age_ms);
        }
        if attached {
            self.next_sync = 0;
            self.last_sync_error.clear();
            if !s.connected && !changed {
                notice(
                    ui,
                    "游戏已断开，已清除旧场景。单独聊天会调用对话模型。",
                    false,
                );
            }
            if s.connected {
                if self.after_game != 0 {
                    self.after_game = 0;
                    ui.set_service_busy(false);
                }
                notice(ui, "已连接游戏，正在同步角色。", false);
            }
        }
        if !self.snapshot.controls && s.controls {
            notice(ui, "已同步，可以查看当前角色的可用操作。", false)
        }
        if !changed
            && self.snapshot.options.conversation.poll_seconds
                != s.options.conversation.poll_seconds
        {
            self.next_sync = 0;
        }
        self.current = Some(instance);
        if !ui.get_dirty() || changed || self.config == s.options {
            self.config = s.options.clone();
            present::settings(ui, &self.config, false, false);
        }
        if changed
            || different
            || self.snapshot.options.conversation.time_labels != s.options.conversation.time_labels
            || self
                .snapshot
                .chat
                .iter()
                .rfind(|m| m.actor == Some(who))
                .map(|m| (&m.body, m.time))
                != s.chat
                    .iter()
                    .rfind(|m| m.actor == Some(who))
                    .map(|m| (&m.body, m.time))
        {
            present::chat(ui, &s, who, self.cleared.get(&who).copied());
        }
        present::headline(ui, &s, true);
        if profiles_changed {
            roster::profiles(ui, &s, who, &self.config);
        }
        roster::info(ui, &s, who);
        self.snapshot = s;
        if changed || different {
            self.clear_book(ui);
            self.voice = None;
            if ui.get_page() == 7 && ui.get_pref_tab() == 6 {
                self.speech(ui, "open", 0);
            }
            if ui.get_page() == 7 && ui.get_pref_tab() == 5 {
                self.recall(ui, "open", 0, 0);
            }
        }
        present::catalog(ui, &self.snapshot, who, &mut self.visible);
    }
    fn offline(&mut self, ui: &Studio) {
        self.voice = None;
        ui.set_voice_state("等待本机后端".into());
        self.clear_book(ui);
        self.leave(ui);
        self.remember(ui, (self.sandbox, false));
        self.close_history(ui);
        self.cleared.clear();
        self.current = None;
        self.compose(ui, "clear");
        ui.set_composing(false);
        ui.set_only_now(false);
        self.seen = 0;
        self.snapshot = Snapshot {
            scene: reference(),
            ..Default::default()
        };
        self.config = self.snapshot.options.clone();
        present::headline(ui, &self.snapshot, false);
        present::settings(ui, &self.config, false, false);
        present::chat(ui, &self.snapshot, self.sandbox, None);
        roster::profiles(ui, &self.snapshot, self.sandbox, &self.config);
        roster::info(ui, &self.snapshot, self.sandbox);
        present::catalog(ui, &self.snapshot, self.sandbox, &mut self.visible);
    }
    fn filter(&mut self, ui: &Studio) {
        match ui.get_page() {
            8 => present::logs(ui, &self.snapshot),
            10 | 12 => reading::filter(ui),
            _ => present::catalog(ui, &self.snapshot, self.actor(), &mut self.visible),
        }
    }
    fn navigate(&mut self, ui: &Studio, page: i32) {
        if page == ui.get_page() || !(0..=12).contains(&page) {
            return;
        }
        if ui.get_page() == 2 {
            self.leave(ui)
        }
        if ui.get_page() == 1 {
            self.close_history(ui);
        }
        if ui.get_page() == 7 {
            self.editor.leave(ui);
        }
        if page == 7 && ui.get_pref_tab() == 0 {
            self.editor.open(ui);
        }
        if ui.get_page() == 11 {
            self.album.clear(ui);
        }
        if !matches!(page, 3 | 4) {
            self.combo.clear();
            ui.set_composing(false);
            ui.set_combination("".into());
        }
        ui.set_only_now(false);
        ui.set_page(page);
        if page == 9 {
            ui.set_selected_person(self.actor().index() as i32);
        }
        if page == 11 {
            self.album.refresh(ui);
        }
        ui.set_search("".into());
        ui.set_alternate(false);
        ui.set_confirm_settings(false);
        if page == 1 {
            present::scroll(ui)
        }
        if page == 2 {
            self.camera.clear(ui)
        }
        self.filter(ui);
        if matches!(page, 1..=6 | 9) && epoch_ms().saturating_sub(self.seen) >= 4500 {
            self.sync(ui, false)
        }
    }

    fn receive(&mut self, ui: &Studio, event: Event) {
        let Event {
            job,
            instance,
            result,
        } = event;
        let now = epoch_ms();
        let waiting = matches!(
            job,
            Job::Send(_)
                | Job::Recall(..)
                | Job::Speech
                | Job::Apply(_)
                | Job::Identify(_)
                | Job::Target(_)
                | Job::ReloadPresets(_)
        );
        if waiting {
            ui.set_busy(false)
        }
        if matches!(job, Job::Send(_)) {
            ui.set_sending(false);
        }
        if matches!(job, Job::Identify(_)) {
            ui.set_identifying(false)
        }
        if matches!(job, Job::Sync(_)) {
            ui.set_syncing(false)
        }
        if matches!(job, Job::Lens(_)) {
            self.lens_active = false;
        }
        let reply = result.unwrap_or_else(Reply::err);
        if matches!(job, Job::Poll) {
            self.poll_active = false;
            if std::mem::take(&mut self.initialize) {
                ui.set_service_busy(false);
                if std::mem::take(&mut self.start_fresh) {
                    if reply.snapshot.as_ref().is_some_and(|s| s.connected) {
                        notice(ui, "游戏正在运行，未切换存档。请先退出游戏。", true);
                    } else {
                        self.current = reply.ok.then_some(instance).flatten();
                        self.launch(ui, Launch::Fresh);
                        return;
                    }
                } else if reply.ok {
                    notice(ui, "已连接本机后端。", false);
                } else {
                    self.launch(ui, Launch::Start);
                    return;
                }
            }
            if reply.ok {
                self.failed_polls = 0;
                if let (Some(s), Some(id)) = (reply.snapshot, instance) {
                    self.update(ui, s, id);
                }
            } else {
                self.failed_polls = self.failed_polls.saturating_add(1);
                if ui.get_online() && self.failed_polls >= 2 {
                    self.offline(ui);
                    if !ui.get_service_busy() {
                        notice(ui, &reply.message, true)
                    }
                }
            }
            return;
        }
        if let Job::Launch(cmd) = job {
            if reply.ok && matches!(cmd, Launch::Stop | Launch::Fresh | Launch::Normal) {
                self.offline(ui)
            }
            if reply.ok && cmd == Launch::Game && !self.snapshot.connected {
                self.after_game = now + 18_000
            }
            ui.set_service_busy(self.after_game > now);
            notice(ui, &reply.message, !reply.ok);
            self.next_poll = 0;
            return;
        }
        if self.current.is_none() || self.current != instance {
            if matches!(job, Job::ReloadPresets(_)) {
                Editor::complete(ui, false, "后端已切换，请核对当前预设。");
            }
            return;
        }
        if matches!(job, Job::Sync(_) | Job::Target(_) | Job::ReloadPresets(_))
            && let (Some(snapshot), Some(id)) = (reply.snapshot, instance)
        {
            self.update(ui, snapshot, id);
        }
        if matches!(job, Job::Speech | Job::Send(_))
            && reply.ok
            && let Some(wave) = reply.wave
        {
            speech::play(ui, wave);
        }
        match job {
            Job::Speech => {
                if let Some(v) = reply.speech {
                    self.show_speech(ui, v);
                }
                if !reply.message.is_empty() {
                    notice(ui, &reply.message, !reply.ok);
                }
                if !reply.ok {
                    ui.set_voice_state(reply.message.into());
                }
            }
            Job::Recall(who, write) => {
                if who == self.actor() {
                    if let Some(book) = reply.recall.filter(|b| b.who == who) {
                        self.show_book(ui, book, write);
                    } else {
                        ui.set_recall_status(reply.message.as_str().into());
                    }
                    notice(ui, &reply.message, !reply.ok);
                } else if ui.get_page() == 7 && ui.get_pref_tab() == 5 {
                    self.recall(ui, "open", 0, 0);
                }
            }
            Job::History(who, seq)
                if seq == self.history_seq && self.actor() == who && ui.get_history_open() =>
            {
                ui.set_history_loading(false);
                if reply.ok {
                    self.history = reply.history.unwrap_or_default();
                    present::records(ui, &self.history, who);
                }
                notice(ui, &reply.message, !reply.ok);
            }
            Job::ReloadPresets(revision) => {
                let applied = reply.ok && self.snapshot.preset_revision == Some(revision);
                Editor::complete(ui, applied, &reply.message);
                self.next_poll = 0;
                if applied {
                    self.camera.clear(ui);
                }
            }
            Job::Target(who) => {
                if reply.ok && self.snapshot.pinned == who && self.snapshot.controls {
                    self.next_sync =
                        now + u64::from(self.snapshot.options.conversation.poll_seconds) * 1000;
                    if ui.get_page() == 9 {
                        self.navigate(ui, 1);
                    }
                }
                notice(ui, &reply.message, !reply.ok);
                self.next_poll = 0;
            }
            Job::Sync(user) => {
                if user || (!reply.ok && self.last_sync_error != reply.message) {
                    notice(ui, &reply.message, !reply.ok);
                }
                self.last_sync_error = if reply.ok {
                    String::new()
                } else {
                    reply.message
                };
                self.next_poll = 0;
            }
            Job::Send(input) => {
                if reply.ok {
                    if let Some((actor, game, text)) = input {
                        let key = (actor, game);
                        if key == (self.actor(), self.snapshot.connected)
                            && ui.get_draft().as_str() == text
                        {
                            ui.set_draft("".into());
                        }
                        if self.drafts.get(&key) == Some(&text) {
                            self.drafts.remove(&key);
                        }
                    }
                    if self.snapshot.connected {
                        self.next_sync = now + 2650;
                    }
                }
                notice(ui, &reply.message, !reply.ok);
                self.next_poll = 0;
            }
            Job::Apply(options) => {
                if reply.ok {
                    self.config = options;
                    present::settings(ui, &self.config, false, false);
                }
                notice(ui, &reply.message, !reply.ok);
                self.next_poll = 0;
            }
            Job::Identify(generation) => {
                if self.camera.generation == generation && self.camera_owner(ui).is_some() {
                    self.camera.identified(ui, reply.ok, &reply.message);
                    self.next_lens = 0;
                } else {
                    notice(ui, "画面或场景已切换，未显示旧识别结果。", false)
                }
            }
            Job::Lens(generation) => {
                if self.camera.generation == generation
                    && let Some(who) = self.camera_owner(ui)
                    && let Some(lens) = reply.camera
                {
                    self.camera.show_server(ui, lens, Some(who));
                }
            }
            _ => {}
        }
    }
    fn tick(&mut self, ui: &Studio) {
        self.editor.tick(ui);
        while let Ok(e) = self.rx.try_recv() {
            self.receive(ui, e)
        }
        let now = epoch_ms();
        if self.after_game != 0 && (self.snapshot.connected || now > self.after_game) {
            self.after_game = 0;
            ui.set_service_busy(false);
        }
        if !self.poll_active
            && now >= self.next_poll
            && (!ui.get_service_busy() || self.initialize || self.after_game > 0)
        {
            self.next_poll = now + if self.current.is_some() { 925 } else { 2300 };
            self.poll_active = true;
            self.dispatch(
                Job::Poll,
                Query::Status {
                    since: self.snapshot.seq,
                },
            );
        }
        if self.snapshot.connected && now >= self.next_sync && !ui.get_syncing() {
            self.sync(ui, false)
        }
        if let Some(who) = self.camera_owner(ui) {
            self.camera.tick(ui, now, who);
            if !self.lens_active && now >= self.next_lens {
                self.lens_active = true;
                self.subscribed = true;
                self.next_lens = now + 710;
                self.dispatch(
                    Job::Lens(self.camera.generation),
                    Query::Lens {
                        last: self.camera.last.clone(),
                        subscribe: true,
                    },
                );
            }
        } else if self.subscribed {
            self.leave(ui)
        }
        present::age(ui, self.seen);
    }
}

pub(super) fn bind_inspector(ui: &Studio) {
    ui.on_inspect_draft(|index, line| {
        CharacterId::ALL
            .get(index as usize)
            .map(|&who| neuromita::game_link::inspect_draft(who, line.as_str()).into())
            .unwrap_or_default()
    });
}
pub fn run(ui: Studio, fresh: bool) -> Result<(), slint::PlatformError> {
    bind_inspector(&ui);
    let app = Rc::new(RefCell::new(App::new(&ui)));
    app.borrow_mut().start_fresh = fresh;
    macro_rules! bind {
        ($name:ident,$app:ident,$ui:ident,[$($arg:ident),*],$body:block)=>{
            let weak=ui.as_weak();
            let handle=app.clone();
            ui.$name(move|$($arg),*|{
                if let Some(window)=weak.upgrade(){
                    let $ui=&window;
                    let $app=&mut *handle.borrow_mut();
                    $body
                }
            });
        }
    }
    bind!(on_navigate, a, w, [page], { a.navigate(w, page) });
    bind!(on_speech, a, w, [code, v], {
        a.speech(w, code.as_str(), v)
    });
    bind!(on_recall, a, w, [code, i, v], {
        a.recall(w, code.as_str(), i, v)
    });
    bind!(on_chat_action, a, w, [code], {
        a.chat_action(w, code.as_str())
    });
    bind!(on_api, a, w, [code, index], {
        a.api(w, code.as_str(), index)
    });
    bind!(on_change_tab, a, w, [index], { a.tab(w, index) });
    bind!(on_launch, a, w, [code], {
        a.launch(
            w,
            match code.as_str() {
                "check" => Launch::Check,
                "game" => Launch::Game,
                "fresh" => Launch::Fresh,
                "normal" => Launch::Normal,
                "start" => Launch::Start,
                "stop" => Launch::Stop,
                _ => return,
            },
        )
    });
    bind!(on_reload, a, w, [], { a.sync(w, true) });
    bind!(on_target, a, w, [index], { a.target(w, index) });
    bind!(on_insert, a, w, [cmd], { a.insert(w, cmd.as_str()) });
    bind!(on_open_photo, a, w, [index], { a.album.show(w, index) });
    bind!(on_refresh_album, a, w, [], { a.album.refresh(w) });
    bind!(on_news_item, a, w, [index], {
        a.navigate(w, 10);
        w.set_selected_entry(index);
    });
    bind!(on_submit, a, w, [], { a.send(w, None) });
    bind!(on_filter, a, w, [], { a.filter(w) });
    bind!(on_quick, a, w, [command], {
        if w.get_controllable() {
            a.send(w, Some(format!("/{command}")))
        }
    });
    bind!(on_compose, a, w, [cmd], { a.compose(w, cmd.as_str()) });
    bind!(on_operate, a, w, [row, which], {
        if let Some(r) = a.visible.get(row as usize)
            && w.get_controllable()
            && r.group == present::group(w)
        {
            if w.get_composing() && which == -1 {
                if let Err(message) = a.combo.add(&a.snapshot, r) {
                    notice(w, message, true)
                } else {
                    notice(w, "已加入组合，填入对话后可检查或修改。", false)
                }
                w.set_combination(a.combo.text().into());
            } else if !w.get_composing()
                && let Some(action) = r.buttons.get(which as usize)
            {
                let text = action.text.clone();
                a.send(w, Some(text));
            }
        }
    });
    bind!(on_photo, a, w, [cmd], { a.photo(w, cmd.as_str()) });
    bind!(on_option, a, w, [key, step], {
        a.option(w, key.as_str(), step)
    });
    ui.set_service_busy(true);
    app.borrow_mut().tick(&ui);
    let timer = slint::Timer::default();
    let weak = ui.as_weak();
    let handle = app.clone();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(175),
        move || {
            if let Some(w) = weak.upgrade() {
                handle.borrow_mut().tick(&w)
            }
        },
    );
    let result = ui.run();
    timer.stop();
    app.borrow_mut().leave(&ui);
    result
}

#[cfg(test)]
mod compact_tests;

#[cfg(test)]
mod bindings {
    use super::*;
    use neuromita::panel::model::{Scene, Turn};
    use slint::Model;
    pub(super) struct LocalDisplay;
    impl slint::platform::Platform for LocalDisplay {
        fn create_window_adapter(
            &self,
        ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
            use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
            Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
        }
    }
    #[test]
    fn role_card_counts_only_the_selected_actors_current_buttons() {
        use neuromita::panel::{
            model::{ActionButton, ActionRow},
            roles::Activity,
        };
        slint::platform::set_platform(Box::new(LocalDisplay)).unwrap();
        let ui = Studio::new().unwrap();
        let mut app = App::new(&ui);
        let id = Uuid::new_v4();
        let me = CharacterId::Ghost;
        let other = CharacterId::Crazy;
        let row = ActionRow {
            group: "wear".into(),
            buttons: vec![ActionButton {
                title: "换上".into(),
                text: "/换装 校服".into(),
            }],
            ..Default::default()
        };
        let mut s = Snapshot {
            seq: 8,
            connected: true,
            controls: true,
            actors: vec![other, me],
            pinned: Some(me),
            primary: Some(other),
            scene: Scene {
                actor: Some(me),
                rows: vec![
                    row.clone(),
                    ActionRow {
                        group: "wear".into(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            ..Default::default()
        };
        app.update(&ui, s.clone(), id);
        assert!(ui.get_chosen().caption.starts_with("已指定"));
        assert!(ui.get_chosen().available.starts_with("可换服装 1 "));
        assert!(
            ui.get_profiles()
                .row_data(other.index())
                .unwrap()
                .available
                .is_empty()
        );
        s.chat.push(Turn {
            actor: Some(other),
            who: "玩家".into(),
            body: "指向另一位的消息".into(),
            player: true,
            time: 140,
        });
        s.scene.rows.push(row);
        s.activity.insert(
            me,
            Activity {
                calls: 4,
                ..Default::default()
            },
        );
        s.seq += 1;
        app.update(&ui, s.clone(), id);
        assert!(ui.get_chosen().available.starts_with("可换服装 2 "));
        assert!(
            ui.get_chosen().session.contains("0 条") && ui.get_chosen().session.contains("4 次")
        );
        let detail = ui.get_profiles().row_data(other.index()).unwrap();
        assert!(detail.session.contains("1 条") && detail.session.contains("0 次"));
        s.seq += 1;
        s.scene.busy = true;
        app.update(&ui, s, id);
        assert!(ui.get_chosen().available.contains("正忙"));
    }
    #[test]
    fn desktop_roles_drafts_filters_and_transitions() {
        // No timers, launcher, worker, sockets, credentials or external files.
        slint::platform::set_platform(Box::new(LocalDisplay)).unwrap();
        let ui = Studio::new().unwrap();
        let mut app = App::new(&ui);
        let mut s = Snapshot {
            seq: 6,
            ..Default::default()
        };
        let key = Uuid::new_v4();
        let first = CharacterId::Kind;
        let second = CharacterId::Gyaru;
        s.options.conversation.home = first;
        s.chat = vec![
            Turn {
                actor: Some(first),
                who: "米塔".into(),
                time: 342,
                body: "收到第一条。".into(),
                player: false,
            },
            Turn {
                actor: Some(second),
                who: "米塔".into(),
                time: 343,
                body: "收到第二条。".into(),
                player: false,
            },
        ];
        s.diagnostics = vec!["731|连接成功".into(), "749|角色已切换".into()];
        app.update(&ui, s.clone(), key);
        assert_eq!(ui.get_chosen().key, first.as_str());
        assert_eq!(ui.get_profiles().row_count(), CharacterId::ALL.len());
        assert_eq!(ui.get_turns().row_count(), 1);
        assert_eq!(ui.get_turns().row_data(0).unwrap().body, "收到第一条。");
        ui.set_draft("留给善良米塔的草稿".into());
        app.navigate(&ui, 9);
        app.target(&ui, second.index() as i32);
        assert_eq!(ui.get_page(), 1);
        assert!(ui.get_draft().is_empty());
        assert_eq!(ui.get_turns().row_data(0).unwrap().body, "收到第二条。");
        app.navigate(&ui, 12);
        ui.set_search("从沙发".into());
        app.filter(&ui);
        assert_eq!(ui.get_entries().row_count(), 1);
        let action = ui.get_entries().row_data(0).unwrap().cmd;
        app.insert(&ui, &action);
        app.insert(&ui, "不应覆盖");
        assert_eq!(ui.get_draft(), "/起身");
        app.target(&ui, first.index() as i32);
        assert_eq!(ui.get_draft(), "留给善良米塔的草稿");
        app.navigate(&ui, 8);
        ui.set_search("角色".into());
        app.filter(&ui);
        assert_eq!(ui.get_logs().row_count(), 1);
        assert_eq!(ui.get_logs().row_data(0).unwrap().body, "角色已切换");
        let before = s.clone();
        s.seq += 1;
        s.connected = true;
        s.controls = true;
        s.scene = Scene {
            actor: Some(first),
            actor_name: "善良米塔".into(),
            ..Default::default()
        };
        s.primary = Some(first);
        s.actors = vec![first, second];
        app.update(&ui, s.clone(), key);
        assert!(ui.get_draft().is_empty());
        app.update(&ui, before, key);
        assert!(ui.get_controllable());
        app.navigate(&ui, 7);
        app.option(&ui, "rounds", 1);
        app.option(&ui, "apply", 0);
        assert!(ui.get_confirm_settings());
        assert!(!ui.get_busy());
        app.option(&ui, "discard", 0);
        assert!(!ui.get_dirty());
        s.seq += 1;
        s.connected = false;
        s.controls = false;
        s.primary = None;
        s.actors.clear();
        s.scene = Scene::default();
        app.update(&ui, s, key);
        assert_eq!(ui.get_draft(), "留给善良米塔的草稿");
        app.target(&ui, second.index() as i32);
        assert_eq!(ui.get_draft(), "/起身");
        assert!(app.rx.try_recv().is_err());
    }
}
