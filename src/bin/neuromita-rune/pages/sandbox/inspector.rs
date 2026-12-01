use super::{local, icon_button};
use crate::desktop::{sandbox_state::{ChangeKind, InspectorTab}, settings_kit as sk, settings_state::Tab, state::{Page, State}, theme::*};
use crate::desktop_common::runtime::Command;
use neuromita::{character::{CharacterId, character_definition}, audio::controller::SpeechSessionPhase, ai_runtime::{AiService, runtime_status::RuntimePhase}, settings::{SettingsArea, TtsBackend, HistoryGenerationMode}};
use rune::{El, ScrollSpec, col, el, row};
use rune_kit::{Menu, MenuItem};

const TABS: [(InspectorTab, &str, char, &str, &str); 3] = [
    (InspectorTab::Session, "session", '\u{f2c2}', "Сессия", "Session"),
    (InspectorTab::State, "state", '\u{f21e}', "Состояние", "State"),
    (InspectorTab::Debug, "debug", '\u{f188}', "Отладка", "Debug"),
];

pub(super) fn view(s: &State, layer: &mut Vec<El>) -> El {
    let ui = &s.sandbox_ui;
    if ui.inspector_collapsed {
        return panel().key("sandbox-inspector-rail").w(60.0).h_full().min_h(0.0).fill(c(SETTINGS_PANEL)).radius(20.0).padding(8.0).pt(14.0).gap(10.0).items_center()
            .child(icon_button("sandbox-inspector-expand", local(s,"Развернуть панель", "Expand panel"), '\u{f100}', 34.0, true, false)
                .on_press(|s: &mut State| s.sandbox_ui.inspector_collapsed = false))
            .child(divider().w(24.0))
            .children(TABS.into_iter().map(|(tab,key,icon,ru,en)| {
                icon_button(&format!("sandbox-rail-{key}"), local(s,ru,en), icon, 38.0, true, ui.inspector == tab)
                    .on_press(move |s: &mut State| { s.sandbox_ui.inspector = tab; s.sandbox_ui.inspector_collapsed = false; })
            }));
    }
    let tabs = row().key("sandbox-inspector-tabs").w_full().h(36.0).gap(6.0).items_center()
        .children(TABS.into_iter().map(|(tab,key,_,ru,en)| {
            let active = ui.inspector == tab;
            let title = local(s,ru,en);
            row().key(format!("sandbox-inspector-{key}")).role("tab").label(&title).checked(active).focusable(true)
                .grow(1.0).min_w(0.0).h(34.0).radius(8.0).center()
                .fill(c(if active {ACCENT_SOFT} else {TRANSPARENT})).hover_fill(c(SETTINGS_BUTTON_HOVER))
                .border(1.0,c(if active {ACCENT_BORDER} else {TRANSPARENT}))
                .child(label(title, 12.0, 650.0, if active {TEXT} else {MUTED}).truncate())
                .on_press(move |s: &mut State| {s.sandbox_ui.character_menu = false; s.sandbox_ui.inspector = tab;})
        }))
        .child(icon_button("sandbox-inspector-collapse", local(s,"Свернуть панель","Collapse panel"), '\u{f101}', 34.0, true,false)
            .on_press(|s: &mut State| {s.sandbox_ui.character_menu = false; s.sandbox_ui.inspector_collapsed = true;}));
    let content = match ui.inspector {
        InspectorTab::Session => session(s,layer),
        InspectorTab::State => character_state(s),
        InspectorTab::Debug => debug(s),
    };
    panel().key("sandbox-inspector").w(420.0).h_full().min_h(0.0).fill(c(SETTINGS_PANEL)).radius(20.0).padding(14.0).gap(10.0)
        .child(tabs)
        .child(col().key(format!("sandbox-inspector-scroll-{:?}", ui.inspector)).w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(content))
}

fn strip(title: String, icon: char, key: &str, content: El) -> El {
    col().key(key).w_full().gap(9.0)
        .child(row().items_center().gap(8.0).child(sk::glyph(icon,14.0,SETTINGS_HERO_ICON)).child(label(title,13.0,750.0,TEXT)))
        .child(divider()).child(content)
}

fn field(s: &State, ru: &str, en: &str, value: String) -> El {
    row().w_full().min_h(30.0).gap(10.0).items_center()
        .child(label(local(s,ru,en),12.0,500.0,MUTED).w(104.0).wrap())
        .child(label(value,12.0,550.0,TEXT).grow(1.0).min_w(0.0).wrap())
}

fn settings(s: &mut State, area: SettingsArea) {
    s.navigate(Page::Settings);
    s.select_settings_tab(Tab::Section(area));
}

fn action(key: &str, title: String, icon: Option<char>, enabled: bool, callback: impl Fn(&mut State) + 'static) -> El {
    sk::button_enabled(key,title,icon,false,enabled).w_full().h(34.0).on_press(move |s: &mut State| if enabled { callback(s) })
}

fn character_choice(s: &State, layer: &mut Vec<El>) -> El {
    let selected = s.selection.map(|v| v.character);
    let enabled = s.sandbox_live() && s.sandbox_ui.media_idle() && s.sandbox_ui.file.is_none();
    let caption = selected.map(|id| s.t(character_definition(id).name)).unwrap_or_else(|| "—".into());
    let trigger = row().key("sandbox-character-trigger").role("button").label(&caption).focusable(enabled).disabled(!enabled)
        .w_full().min_w(0.0).h(32.0).radius(8.0).px(8.0).gap(6.0).items_center()
        .fill(c(SETTINGS_FIELD)).border(1.0,c(SETTINGS_FIELD_BORDER)).hover_fill(c(SETTINGS_BUTTON_HOVER))
        .child(label(caption,12.0,550.0,TEXT).grow(1.0).min_w(0.0).truncate())
        .child(sk::glyph('\u{f078}',10.0,MUTED))
        .on_press(|s: &mut State| if s.sandbox_live() && s.sandbox_ui.media_idle() {s.sandbox_ui.character_menu = !s.sandbox_ui.character_menu;});
    let mut menu = Menu::new("sandbox-character-menu").trigger(trigger).min_width(210.0).open(s.sandbox_ui.character_menu)
        .on_close(|s: &mut State| s.sandbox_ui.character_menu = false);
    for id in CharacterId::ALL {
        menu = menu.item(MenuItem::new(s.t(character_definition(id).name)).key(format!("sandbox-character-{}", id.as_str())).checked(selected == Some(id)).on_select(move |s: &mut State| {
            s.sandbox_ui.character_menu = false;
            if s.sandbox_live() && s.sandbox_ui.media_idle() && s.sandbox_ui.file.is_none() {
                if let Some(origin) = s.origin().filter(|o| o.character != id) { s.dispatch(Command::Select(origin,id)); }
            }
        }));
    }
    row().w_full().min_h(32.0).gap(8.0).items_center()
        .child(label(local(s,"Персонаж","Character"),12.0,500.0,MUTED).w(104.0))
        .children(selected.and_then(|id| s.assets.portrait(id,22.0)))
        .child(col().grow(1.0).min_w(0.0).child(menu.build(&sk::form_kit(),layer)))
        .child(icon_button("sandbox-character-settings",local(s,"Настройки персонажа","Character settings"),'\u{f013}',28.0,selected.is_some(),false)
            .on_press(|s: &mut State| s.sandbox_open_character_settings(false)))
}

fn prompt_name(s: &State) -> String {
    s.selection.and_then(|selection| s.settings.as_ref().and_then(|snapshot| snapshot.values.characters.for_character(selection.character).prompt_set.clone()))
        .unwrap_or_else(|| if s.selection.is_some() && s.settings.is_some() { local(s,"По умолчанию","Default selection") } else {"—".into()})
}

fn model_name(s: &State) -> String {
    s.conversation.as_ref().map(|snapshot| match &snapshot.model {
        Ok(model) => match &snapshot.preset_name {Some(name) => format!("{name} · {model}"), None => model.clone()},
        Err(_) => local(s,"Не настроена","Not configured"),
    }).unwrap_or_else(|| "—".into())
}

fn status_row(s: &State, key: &str, title: String, detail: String, color: &str, area: SettingsArea) -> El {
    row().key(key).w_full().min_h(34.0).gap(8.0).items_center()
        .child(el().size(9.0,9.0).radius(4.5).fill(c(color)))
        .child(col().grow(1.0).min_w(0.0).gap(2.0).child(label(title,12.0,650.0,TEXT)).child(label(detail,11.0,400.0,MUTED).wrap()))
        .child(icon_button(&format!("{key}-settings"),local(s,"Открыть настройки","Open settings"),'\u{f013}',28.0,true,false)
            .on_press(move |s: &mut State| settings(s,area)))
}

fn status(s: &State) -> El {
    let values = s.settings.as_ref().map(|v| &v.values);
    let tts = values.map(|v| &v.speech.tts);
    let voice_ready = s.runtime_status.service(AiService::Tts).phase == RuntimePhase::ModelReady;
    let voice = match tts {
        Some(p) if p.enabled && values.is_some_and(|v|v.voice.in_launcher) => match p.backend {
            TtsBackend::Local => if p.local_model_id.is_empty() {local(s,"Модель не выбрана","No model selected")} else {p.local_model_id.clone()},
            TtsBackend::Telegram => local(s,"Telegram · настроено","Telegram · configured"),
            TtsBackend::Api => if p.api_model.is_empty() {local(s,"API · модель не выбрана","API · no model selected")} else {format!("API · {}",p.api_model)},
        },
        Some(_) => local(s,"Не активен в лаунчере","Inactive in launcher"),
        None => "—".into(),
    };
    let voice_active = values.is_some_and(|v| v.voice.in_launcher && v.speech.tts.enabled && v.speech.tts.backend == TtsBackend::Local) && voice_ready;
    let asr = &s.asr_ui.session;
    let mic = match &asr.phase {
        SpeechSessionPhase::Listening => local(s,"Прослушивание","Listening"),
        SpeechSessionPhase::Starting => local(s,"Запуск…","Starting…"),
        SpeechSessionPhase::Stopping => local(s,"Остановка…","Stopping…"),
        SpeechSessionPhase::Failed => local(s,"Ошибка захвата","Capture failed"),
        SpeechSessionPhase::Stopped => local(s,"Не активен","Not active"),
    };
    let rag = values.map(|v| match v.history_generation.mode {
        HistoryGenerationMode::Off => local(s,"Отключён","Disabled"),
        HistoryGenerationMode::Keyword => local(s,"Ключевые слова","Keyword"),
        HistoryGenerationMode::Fts => "FTS".into(),
        HistoryGenerationMode::Vector => local(s,"Векторный","Vector"),
        HistoryGenerationMode::Fusion => local(s,"Гибридный","Fusion"),
    }).unwrap_or_else(|| "—".into());
    col().w_full().gap(7.0)
        .child(status_row(s,"sandbox-status-voice",local(s,"Голос","Voice"),voice,if voice_active {SUCCESS}else{SUBTLE},SettingsArea::Voice))
        .child(status_row(s,"sandbox-status-mic",local(s,"Микрофон","Microphone"),mic,if asr.phase==SpeechSessionPhase::Listening {SUCCESS}else if asr.phase==SpeechSessionPhase::Failed {DANGER}else{SUBTLE},SettingsArea::Asr))
        .child(status_row(s,"sandbox-status-rag",local(s,"RAG / память","RAG / memory"),rag,SUBTLE,SettingsArea::Models))
}

fn session(s: &State, layer: &mut Vec<El>) -> El {
    let capture = &s.sandbox_ui.capture;
    let available = capture.as_ref().is_some_and(|v| v.available);
    let idle = s.sandbox_live() && s.sandbox_ui.media_idle() && s.sandbox_ui.file.is_none();
    col().w_full().gap(18.0)
        .child(strip(local(s,"Активная сессия","Active session"),'\u{f2c2}',"sandbox-session-active", col().w_full().gap(6.0)
            .child(character_choice(s,layer)).child(field(s,"Набор промптов","Prompt set",prompt_name(s)))
            .child(field(s,"Модель","Model",model_name(s)))))
        .child(strip(local(s,"Статус","Status"),'\u{f83e}',"sandbox-session-status",status(s)))
        .child(strip(local(s,"Захват","Capture"),'\u{f030}',"sandbox-session-capture",col().w_full().gap(8.0)
            .child(status_row(s,"sandbox-status-capture",local(s,"Захват экрана / камеры","Screen / camera"), if available {local(s,"Ручной захват доступен","Manual capture available")}else if capture.is_none(){local(s,"Ожидание службы захвата","Waiting for capture service")}else{local(s,"Источник недоступен","Source unavailable")},if available{SUCCESS}else{SUBTLE},SettingsArea::Images))
            .child(action("sandbox-session-media",local(s,"Открыть панель захвата","Open capture panel"),Some('\u{f030}'),s.sandbox_live(),|s| s.sandbox_ui.capture_open = !s.sandbox_ui.capture_open))))
        .child(strip(local(s,"Быстрые действия","Quick actions"),'\u{f0e7}',"sandbox-session-actions",col().w_full().gap(6.0)
            .child(action("sandbox-last-request",local(s,"Посмотреть последний запрос","View last request"),None,s.sandbox_live(),State::sandbox_diagnostics))
            .child(action("sandbox-open-character-settings",local(s,"Настройки персонажа","Character settings"),None,s.selection.is_some(),|s|s.sandbox_open_character_settings(false)))
            .child(action("sandbox-full-settings",local(s,"Полные настройки","Full settings"),None,true,|s|s.navigate(Page::Settings)))
            .child(action("sandbox-reset-character",local(s,"Сбросить персонажа","Reset character"),None,idle && s.conversation.is_some(),|s|s.sandbox_change(ChangeKind::Reset)).border(1.0,c(DANGER)))))
}

fn character_state(s: &State) -> El {
    let mut state = col().w_full().gap(9.0);
    if let Some(snapshot) = &s.conversation {
        for (ru,en,value) in [("Отношение","Attitude",snapshot.state.attitude),("Скука","Boredom",snapshot.state.boredom),("Стресс","Stress",snapshot.state.stress)] {
            state = state.child(row().w_full().items_center().child(label(local(s,ru,en),12.0,600.0,TEXT)).child(spacer()).child(label(format!("{value:.1}"),12.0,600.0,MUTED)))
                .child(el().w_full().h(6.0).radius(3.0).fill(c(CONTROL)).child(el().h(6.0).w_frac((value.clamp(0.0,100.0)/100.0) as f32).radius(3.0).fill(c(ACCENT))));
        }
        state = state.child(field(s,"Ответов принято","Accepted replies",snapshot.state.accepted_replies.to_string()));
    } else { state = state.child(sk::hint(s.t(super::super::super::strings::chat_wait()))); }
    let messages = s.conversation.as_ref().map(|v| v.messages.len().to_string()).unwrap_or_else(||"—".into());
    let last = s.conversation.as_ref().and_then(|v|v.messages.last()).map(|m|m.sequence.to_string()).unwrap_or_else(||"—".into());
    col().w_full().gap(16.0)
        .child(strip(local(s,"Состояние персонажа","Character state"),'\u{f21e}',"sandbox-character-state",state))
        .child(strip(local(s,"Контекст и память","Context & memory"),'\u{f5dc}',"sandbox-context-memory",col().w_full().gap(6.0)
            .child(field(s,"Сообщений в окне","Messages in window",messages))
            .child(field(s,"Последнее событие","Last event sequence",last))
            .child(action("sandbox-open-memory",local(s,"Открыть RAG / память","Open RAG / memory"),None,true,|s|settings(s,SettingsArea::Models)))))
}

fn debug(s: &State) -> El {
    let character = s.selection.map(|v|s.t(character_definition(v.character).name)).unwrap_or_else(||"—".into());
    let selection = s.selection.map(|v|v.revision.to_string()).unwrap_or_else(||"—".into());
    let anchor = s.conversation.as_ref().map(|v|v.at.through.to_string()).unwrap_or_else(||"—".into());
    let revision = s.settings.as_ref().map(|v|v.revision.to_string()).unwrap_or_else(||"—".into());
    let mut diagnostics = col().w_full().gap(8.0)
        .child(action("sandbox-debug-request",local(s,"Посмотреть последний запрос","View last request"),Some('\u{f188}'),s.sandbox_live() && !s.sandbox_ui.diagnostics_pending,State::sandbox_diagnostics))
        .child(action("sandbox-debug-api",local(s,"Открыть API-настройки","Open API settings"),None,true,|s|settings(s,SettingsArea::Api)));
    if s.sandbox_ui.diagnostics_pending { diagnostics=diagnostics.child(sk::hint(local(s,"Чтение диагностики…","Reading diagnostics…"))); }
    if let Some(text) = &s.sandbox_ui.diagnostics { diagnostics=diagnostics.child(label(text,11.0,400.0,TEXT).wrap()); }
    col().w_full().gap(16.0)
        .child(strip(local(s,"Контекст сессии","Session context"),'\u{f0ae}',"sandbox-debug-session",col().w_full().gap(6.0)
            .child(field(s,"Персонаж","Character",character)).child(field(s,"Промпты","Prompts",prompt_name(s))).child(field(s,"Модель","Model",model_name(s)))
            .child(field(s,"Ревизия выбора","Selection revision",selection)).child(field(s,"Позиция Timeline","Timeline position",anchor)).child(field(s,"Ревизия настроек","Settings revision",revision))))
        .child(strip(local(s,"Диагностика","Diagnostics"),'\u{f7d9}',"sandbox-debug-diagnostics",diagnostics))
}
