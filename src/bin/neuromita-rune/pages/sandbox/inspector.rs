use super::{local, icon_button};
use crate::desktop::{sandbox_state::{ChangeKind, InspectorTab}, settings_kit as sk, settings_state::{Edit, Tab}, state::{Page, State}, theme::*};
use crate::desktop_common::runtime::Command;
use neuromita::{character::{CharacterId, character_definition}, audio::controller::SpeechSessionPhase, ai_runtime::{AiService, runtime_status::RuntimePhase}, settings::{SettingsArea, TtsBackend, HistoryGenerationMode}};
use rune::{Align, El, ScrollSpec, Side, col, el, row};
use rune_kit::{Menu, MenuItem};

const TABS: [(InspectorTab, &str, char, &str, &str); 4] = [
    (InspectorTab::Session, "session", '\u{f2c2}', "Сессия", "Session"),
    (InspectorTab::State, "state", '\u{f21e}', "Состояние", "State"),
    (InspectorTab::Debug, "debug", '\u{f188}', "Отладка", "Debug"),
    (InspectorTab::Actions, "actions", '\u{f141}', "Ещё", "More"),
];

pub(super) fn trigger(s: &State) -> El {
    icon_button("sandbox-inspector-toggle", local(s,"Контекст и действия", "Context and actions"), '\u{f013}', 36.0, true, s.sandbox_ui.inspector_open)
        .expanded(s.sandbox_ui.inspector_open)
        .on_press(|s: &mut State| {
            s.sandbox_ui.character_menu = false;
            s.sandbox_ui.inspector_open = !s.sandbox_ui.inspector_open;
        })
}

fn close(s: &mut State) {
    s.sandbox_ui.inspector_open = false;
}

pub(super) fn overlay(s: &State, layer: &mut Vec<El>) {
    if !s.sandbox_ui.inspector_open { return; }
    let tabs = row().key("sandbox-inspector-tabs").w_full().h(32.0).gap(3.0).items_center()
        .children(TABS.into_iter().map(|(tab,key,_,ru,en)| {
            let active = s.sandbox_ui.inspector == tab;
            let title = local(s,ru,en);
            row().key(format!("sandbox-inspector-{key}")).role("tab").label(&title).checked(active).focusable(true)
                .grow(1.0).min_w(0.0).h(30.0).radius(7.0).center()
                .fill(c(if active {ACCENT_SOFT} else {TRANSPARENT})).hover_fill(c(SETTINGS_BUTTON_HOVER))
                .child(label(title, 12.0, 600.0, if active {TEXT} else {MUTED}).truncate())
                .on_press(move |s: &mut State| s.sandbox_ui.inspector = tab)
        }));
    let content = match s.sandbox_ui.inspector {
        InspectorTab::Session => session(s,layer),
        InspectorTab::State => character_state(s),
        InspectorTab::Debug => debug(s),
        InspectorTab::Actions => actions(s),
    };
    layer.push(col().key("sandbox-inspector").role("dialog").label(local(s,"Контекст сессии","Session context"))
        .w(320.0).max_h(530.0).min_h(0.0).padding(12.0).gap(9.0)
        .radius(14.0).fill(c(PANEL)).border(1.0,c(BORDER)).shadow(6.0,24.0,c("#00000066"))
        .child(row().w_full().items_center().gap(6.0)
            .child(label(local(s,"Контекст сессии","Session context"),14.0,700.0,TEXT))
            .child(spacer())
            .child(icon_button("sandbox-inspector-close",local(s,"Закрыть","Close"),'\u{f00d}',28.0,true,false).on_press(close)))
        .child(tabs)
        .child(divider())
        .child(col().key(format!("sandbox-inspector-scroll-{:?}", s.sandbox_ui.inspector)).w_full().max_h(430.0).shrink().min_h(0.0).scroll(ScrollSpec::default()).child(content))
        .focus_return("sandbox-inspector-toggle").modal(true,close).modal_wheel_outside(true)
        .anchored_fit("sandbox-inspector-toggle",Side::Left,Align::Start,8.0));
}

fn strip(title: String, icon: char, key: &str, content: El) -> El {
    col().key(key).w_full().gap(7.0)
        .child(row().items_center().gap(6.0).child(sk::glyph(icon,12.0,SUBTLE)).child(label(title,12.0,700.0,MUTED)))
        .child(content)
}

fn field(s: &State, ru: &str, en: &str, value: String) -> El {
    row().w_full().min_h(25.0).gap(8.0).items_center()
        .child(label(local(s,ru,en),12.0,500.0,MUTED).w(98.0).wrap())
        .child(label(value,12.0,550.0,TEXT).grow(1.0).min_w(0.0).wrap())
}

fn settings(s: &mut State, area: SettingsArea) {
    s.navigate(Page::Settings);
    s.select_settings_tab(Tab::Section(area));
}

fn action(key: &str, title: String, icon: Option<char>, enabled: bool, callback: impl Fn(&mut State) + 'static) -> El {
    sk::button_enabled(key,title,icon,false,enabled).w_full().h(30.0).justify_start().fill(c(TRANSPARENT)).border(1.0,c(TRANSPARENT)).on_press(move |s: &mut State| if enabled { callback(s) })
}

pub(super) fn roster_name(s:&State)->String {
    if let Some(roster)=s.chat_roster().filter(|r|r.is_group()) {
        let count=roster.len();
        if s.locale.as_str()=="ru" {format!("{count} {}",if count<=4{"Миты"}else{"Мит"})} else {format!("{count} Mitas")}
    } else {s.selection.map(|v|s.t(character_definition(v.character).name)).unwrap_or_else(||"—".into())}
}

pub(super) fn roster_avatars(s:&State,size:f32)->El {
    let members:Vec<_>=s.chat_roster().map(|r|r.members().collect()).unwrap_or_else(||s.selection.map(|v|v.character).into_iter().collect());
    let shown=members.len().min(3);
    let shift=size*0.62;
    let mut group=el().size(if shown==0{size}else{size+shift*(shown-1) as f32},size);
    for (i,id) in members.into_iter().take(shown).enumerate().rev(){
        group=group.child(el().size(size,size).pin(Some(i as f32*shift),Some(0.0),None,None).radius(size/2.0).fill(c(PANEL)).border(1.0,c(BORDER)).center().children(s.assets.portrait(id,size-2.0)));
    }
    group
}

pub(super) fn character_choice(s: &State, layer: &mut Vec<El>) -> El {
    let selected=s.selection.map(|v|v.character);
    let enabled=s.sandbox_live() && s.conversation.is_some() && s.sandbox_ui.media_idle() && s.sandbox_ui.file.is_none();
    let caption=roster_name(s);
    let trigger=row().key("sandbox-character-trigger").role("button").label(&caption).focusable(enabled).disabled(!enabled)
        .w_full().min_w(0.0).h(32.0).radius(8.0).px(8.0).gap(6.0).items_center()
        .fill(c(SETTINGS_FIELD)).border(1.0,c(SETTINGS_FIELD_BORDER)).hover_fill(c(SETTINGS_BUTTON_HOVER))
        .child(roster_avatars(s,22.0))
        .child(label(caption,12.0,550.0,TEXT).grow(1.0).min_w(0.0).truncate())
        .child(sk::glyph('\u{f078}',10.0,MUTED))
        .on_press(|s:&mut State|if s.sandbox_live()&&s.sandbox_ui.media_idle()&&s.conversation.is_some(){
            s.sandbox_ui.character_menu=!s.sandbox_ui.character_menu;
            s.sandbox_ui.roster_edit=s.chat_roster().filter(|r|r.is_group()).map(|r|r.members().collect());
        });
    let editing=s.sandbox_ui.roster_edit.as_ref();
    let mut menu=Menu::new("sandbox-character-menu").trigger(trigger).min_width(230.0).open(s.sandbox_ui.character_menu)
        .on_close(|s:&mut State|{s.sandbox_ui.character_menu=false;s.sandbox_ui.roster_edit=None;});
    for id in CharacterId::ALL {
        let checked=editing.map_or(selected==Some(id),|members|members.contains(&id));
        let mut item=MenuItem::new(s.t(character_definition(id).name)).key(format!("sandbox-character-{}",id.as_str())).checked(checked);
        if let Some(portrait)=s.assets.portrait(id,26.0){item=item.lead(portrait);}
        menu=menu.item(item.on_select(move|s:&mut State|{
            if !s.sandbox_live()||!s.sandbox_ui.media_idle()||s.sandbox_ui.file.is_some(){return;}
            if let Some(members)=s.sandbox_ui.roster_edit.as_mut(){
                if members.contains(&id){members.retain(|member|*member!=id);}else{members.push(id);}
            }else{
                s.sandbox_ui.character_menu=false;
                if let Some(origin)=s.origin(){s.dispatch(Command::Select(origin,id));}
            }
        }));
    }
    menu=menu.separator().item(MenuItem::new(local(s,"Групповой диалог","Group dialogue")).key("sandbox-group-toggle").checked(editing.is_some()).on_select(|s:&mut State|{
        if s.sandbox_ui.roster_edit.is_some(){s.sandbox_ui.roster_edit=None;}
        else{s.sandbox_ui.roster_edit=Some(s.chat_roster().map(|r|r.members().collect()).unwrap_or_default());}
    }));
    if let Some(members)=editing {
        let roster=neuromita::presentation::ChatRoster::new(members.iter().copied()).ok().filter(|r|r.is_group());
        let count=members.len();
        let title=if count>=2{format!("{} ({count})",local(s,"Применить","Apply"))}else{local(s,"Выберите минимум двух","Select at least two")};
        menu=menu.item(MenuItem::new(title).key("sandbox-group-apply").disabled(roster.is_none()).on_select(move|s:&mut State|{
            if let (Some(roster),Some(origin))=(roster,s.origin()){
                if s.dispatch(Command::SelectRoster(origin,roster)){s.sandbox_ui.character_menu=false;s.sandbox_ui.roster_edit=None;}
            }
        }));
    }
    menu.build(&sk::form_kit(),layer)
}

fn prompt_name(s: &State) -> String {
    s.selection.and_then(|selection| s.settings.as_ref().and_then(|snapshot| snapshot.values.characters.for_character(selection.character).prompt_set.clone()))
        .unwrap_or_else(|| if s.selection.is_some() && s.settings.is_some() { local(s,"По умолчанию","Default selection") } else {"—".into()})
}

pub(super) fn model_name(s: &State) -> String {
    if s.group_mode(){return local(s,"По настройкам персонажей","Per-character settings");}
    s.conversation.as_ref().map(|snapshot| match &snapshot.model {
        Ok(model) => match &snapshot.preset_name {Some(name) => format!("{name} · {model}"), None => model.clone()},
        Err(_) => local(s,"Не настроена","Not configured"),
    }).unwrap_or_else(|| "—".into())
}

fn status_row(s: &State, key: &str, title: String, detail: String, color: &str, area: SettingsArea, control: Option<El>) -> El {
    row().key(key).w_full().min_h(34.0).gap(8.0).items_center()
        .child(el().size(9.0,9.0).radius(4.5).fill(c(color)))
        .child(col().grow(1.0).min_w(0.0).gap(2.0).child(label(title,12.0,650.0,TEXT)).child(label(&detail,11.0,400.0,MUTED).truncate().help(detail)))
        .children(control)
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
    let ready=s.sandbox_live() && !s.settings_locked();
    let voice_on=values.is_some_and(|v|v.voice.in_launcher);
    let mic_on=values.is_some_and(|v|v.speech.asr.enabled);
    let mut result=col().w_full().gap(8.0)
        .child(status_row(s,"sandbox-status-voice",local(s,"Голос","Voice"),voice,if voice_active {SUCCESS}else{SUBTLE},SettingsArea::Voice,Some(sk::switch(s,"sandbox-voice-toggle",local(s,"Голос в лаунчере","Voice in launcher"),voice_on,Edit::VoiceInChat(!voice_on),ready))))
        .child(status_row(s,"sandbox-status-mic",local(s,"Микрофон","Microphone"),mic,if asr.phase==SpeechSessionPhase::Listening {SUCCESS}else if asr.phase==SpeechSessionPhase::Failed {DANGER}else{SUBTLE},SettingsArea::Asr,Some(sk::switch(s,"sandbox-mic-toggle",local(s,"Распознавание речи","Speech recognition"),mic_on,Edit::AsrEnabled(!mic_on),ready))));
    if let Some(v)=values.filter(|_|mic_on) {
        let instant=v.speech.asr.instant_send;
        result=result.child(row().key("sandbox-mic-instant-row").w_full().min_h(24.0).pl(10.0).gap(6.0).items_center()
            .child(label(local(s,"Отправлять сразу","Send instantly"),11.0,500.0,MUTED).grow(1.0).min_w(0.0).wrap())
            .child(sk::switch(s,"sandbox-mic-instant-toggle",local(s,"Отправлять сразу","Send instantly"),instant,Edit::InstantSend(!instant),ready))
            .child(el().w(28.0)));
    }
    result.child(status_row(s,"sandbox-status-rag","RAG".into(),rag,SUBTLE,SettingsArea::Models,None))
}

fn session(s: &State, _layer: &mut Vec<El>) -> El {
    let capture = &s.sandbox_ui.capture;
    let available = capture.as_ref().is_some_and(|v| v.available);
    col().w_full().gap(12.0)
        .child(strip(local(s,"Сессия","Session"),'\u{f2c2}',"sandbox-session-active", col().w_full().gap(6.0)
            .child(field(s,"Модель","Model",model_name(s)))
            .child(field(s,"Промпт","Prompt",prompt_name(s)))
            .child(action("sandbox-open-character-settings",local(s,"Настройки персонажа","Character settings"),None,s.selection.is_some(),|s|s.sandbox_open_character_settings(false)))))
        .child(divider())
        .child(strip(local(s,"Статус","Status"),'\u{f83e}',"sandbox-session-status",status(s)))
        .child(divider())
        .child(strip(local(s,"Захват","Capture"),'\u{f030}',"sandbox-session-capture",col().w_full().gap(8.0)
            .child(status_row(s,"sandbox-status-capture",local(s,"Захват экрана / камеры","Screen / camera"), if available {local(s,"Ручной захват доступен","Manual capture available")}else if capture.is_none(){local(s,"Ожидание службы захвата","Waiting for capture service")}else{local(s,"Источник недоступен","Source unavailable")},if available{SUCCESS}else{SUBTLE},SettingsArea::Images,Some(sk::switch_control("sandbox-session-media",local(s,"Панель ручного захвата","Manual capture panel"),s.sandbox_ui.capture_open,s.sandbox_live()&&!s.group_mode(),|s|{s.sandbox_ui.capture_open=!s.sandbox_ui.capture_open;close(s);}))))))
}

fn actions(s: &State) -> El {
    let live=s.sandbox_live();
    let can_change=live && !s.group_mode() && s.conversation.is_some() && s.sandbox_ui.media_idle() && s.sandbox_ui.file.is_none();
    col().w_full().gap(6.0)
        .child(action("sandbox-history",local(s,"История диалога","Conversation history"),Some('\u{f1c0}'),live && !s.group_mode(),|s|s.sandbox_open_character_settings(true)))
        .child(action("sandbox-refresh",local(s,"Обновить диалог","Refresh conversation"),Some('\u{f021}'),live,|s|{if s.dispatch(Command::Refresh){close(s);}}))
        .child(action("sandbox-last-request",local(s,"Последний запрос","Last request"),Some('\u{f188}'),live,State::sandbox_diagnostics))
        .child(action("sandbox-header-guide",s.t(super::super::super::strings::ref_sandbox_header_guide()),Some('\u{f05a}'),live && !s.guide_pending,|s|{close(s);s.guide_change(neuromita::onboarding::GuideChange::MarkIncomplete);}))
        .child(divider())
        .child(action("sandbox-clear",local(s,"Очистить чат","Clear chat"),Some('\u{f1f8}'),can_change,|s|s.sandbox_change(ChangeKind::Clear)))
        .child(action("sandbox-reset-character",local(s,"Сбросить контекст","Reset context"),Some('\u{f0e2}'),can_change,|s|s.sandbox_change(ChangeKind::Reset)))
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
