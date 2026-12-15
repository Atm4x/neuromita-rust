//! Request-local presentation; accepted messages still come exclusively from Timeline.
use super::{icon_button, local, character_avatar};
use crate::desktop::{sandbox_projection::RequestPhase, settings_kit as sk, state::State, strings, theme::*};
use crate::desktop_common::contracts::Command;
use neuromita::{character::character_definition, presentation::{ConversationSnapshot, GroupPhase}};
use rune::{El, LoopSpec, Transition, col, el, row};

fn dots() -> El {
    row().gap(4.0).items_center().children((0..3).map(|i| {
        el().key(format!("thinking-dot-{i}")).size(5.0,5.0).radius(2.5).fill(c(ACCENT_HOVER))
            .looping(LoopSpec::opacity(1.0, i as f64 * 0.13, 0.25, 1.0))
    }))
}

pub(super) fn view(s: &State, snapshot: &ConversationSnapshot) -> Option<El> {
    let request = match s.sandbox_ui.conversation.request_visual() {
        Some(request)=>request,
        None=>{
            let turn=snapshot.group.as_ref()?.turn.as_ref()?;
            let (status,error,busy)=match &turn.phase {
                GroupPhase::Waiting|GroupPhase::Running=>(local(s,"Ожидает…","Waiting…"),None,true),
                GroupPhase::Failed(error)=>(local(s,"Не удалось продолжить диалог","Group dialogue failed"),Some(error.as_str()),false),
                GroupPhase::Cancelled=>(local(s,"Диалог остановлен","Dialogue stopped"),None,false),
                GroupPhase::Completed=>return None,
            };
            let retry = turn.retryable && !busy;
            return Some(row().key("sandbox-group-progress").w_full().gap(9.0).items_start().py(5.0)
                .child(character_avatar(s,turn.speaker,30.0))
                .child(super::messages::bubble_limit(s,col().min_w(0.0).gap(5.0)
                    .child(label(s.t(character_definition(turn.speaker).name),12.0,700.0,"#FF8FC8"))
                    .child(row().items_center().gap(7.0).child(label(status,12.0,550.0,if error.is_some(){DANGER}else{MUTED})).children(busy.then(dots)).children(retry.then(||group_retry_button(s))))
                    .children(error.map(|e|label(e,11.0,400.0,MUTED).wrap_anywhere())),0.0))
                .child(spacer()));
        }
    };
    let id = request.id;
    let status = match request.phase {
        RequestPhase::Waiting => local(s,"Ожидает…","Waiting…"),
        RequestPhase::Thinking => local(s,"Думает…","Thinking…"),
        RequestPhase::Typing => local(s,"Печатает…","Typing…"),
        RequestPhase::TextReady => local(s,"Ответ готов…","Response ready…"),
        RequestPhase::Voice => local(s,"Озвучивает…","Generating voice…"),
        RequestPhase::Accepting => local(s,"Завершает ответ…","Finishing response…"),
        RequestPhase::VoiceFailed => local(s,"Не удалось озвучить ответ","Voice generation failed"),
        RequestPhase::TextFailed => local(s,"Не удалось получить ответ","Response failed"),
        RequestPhase::InternalError => local(s,"Ошибка диалога","Conversation error"),
        RequestPhase::Stopped => local(s,"Ответ остановлен","Response stopped"),
    };
    let (busy, retry, error, partial) = (request.busy, request.retry, request.error.as_deref(), request.partial.as_deref());
    let origin = s.origin();
    let scope=super::action_scope(s);
    let name=s.t(character_definition(request.character).name);
    let mut body = col().min_w(0.0).gap(5.0)
        .child(label(name,12.0,700.0,"#FF8FC8").wrap())
        .child(row().key(if error.is_some(){"sandbox-request-error"}else if busy{"sandbox-request-status"}else{"sandbox-request-stopped"}).items_center().gap(7.0)
            .children(error.as_ref().map(|_|sk::glyph('\u{f071}',12.0,DANGER)))
            .child(label(status,12.0,550.0,if error.is_some(){DANGER}else{MUTED}).wrap())
            .children(busy.then(dots))
            .children(snapshot.group.as_ref().and_then(|g|g.turn.as_ref()).is_some_and(|t|t.retryable && !t.busy()).then(||group_retry_button(s)))
            .children(retry.then(|| icon_button("chat-retry",local(s,"Повторить ответ","Retry response"),'\u{f021}',28.0,s.sandbox_live(),false)
                .on_press(move|s:&mut State|{if scope(s) && s.sandbox_ui.conversation.request_visual().is_some_and(|r|r.id==id && r.retry) && let Some(o)=s.origin().filter(|o|Some(*o)==origin){s.dispatch(Command::Retry(o,id));}}).build())));
    if let Some((name, executing)) = &request.tool {
        body=body.child(row().gap(6.0).items_center().child(sk::glyph('\u{f0ad}',12.0,SUBTLE))
            .child(label(format!("{} · {}",if *executing{local(s,"Инструмент","Tool")}else{local(s,"Подготовка инструмента","Preparing tool")},name),11.0,500.0,SUBTLE).wrap()));
    }
    if partial.is_some() {
        body=body.child(col().key("sandbox-streamed-text").w_fit().min_w(0.0).padding(10.0).radius(12.0).fill(c("#2E1834F4"))
            .border(1.0,c("#FF84BF46")).clip_rounded(12.0).instant_changes()
            .retained(&s.sandbox_ui.conversation.stream_region, |s: &State, _| {
                let text = s.sandbox_ui.conversation.streaming_content().map_or("", |(_, text)| text);
                label(text,super::messages::font(s),400.0,TEXT).key("sandbox-streamed-label").wrap_anywhere().reveal(0.20).selectable(true)
            }));
    }
    if let Some(error)=error {
        body=body.child(label(error,11.0,400.0,MUTED).key("sandbox-request-error-detail").wrap_anywhere().selectable(true));
    }
    Some(row().key(format!("chat-progress-{}",id.0)).w_full().gap(9.0).items_start().py(5.0)
        .streaming(partial.is_some())
        .transition(Transition::offset(0.0,5.0).combined(Transition::opacity()))
        .child(el().key("chat-progress").size(30.0,30.0).child(character_avatar(s,request.character,30.0)))
        .child(super::messages::bubble_limit(s,body,0.0)).child(spacer()))
}

fn group_retry_button(s: &State) -> El {
    let origin = s.origin();
    let scope=super::action_scope(s);
    let input=s.sandbox_ui.conversation.snapshot().and_then(|v|v.group.as_ref()?.turn.as_ref()).map(|t|t.input);
    icon_button("chat-group-retry",local(s,"Продолжить ответы группы","Resume group replies"),'\u{f021}',28.0,s.sandbox_live(),false)
        .on_press(move |s:&mut State| if scope(s) && s.sandbox_ui.conversation.snapshot().and_then(|v|v.group.as_ref()?.turn.as_ref()).is_some_and(|t|Some(t.input)==input && t.retryable && !t.busy()) && let Some(origin)=s.origin().filter(|o|Some(*o)==origin) { s.dispatch(Command::RetryGroup(origin)); }).build()
}

pub(super) fn send_button(s: &State) -> El {
    let scope=super::action_scope(s);
    if s.group_busy() {
        let input=s.sandbox_ui.conversation.snapshot().and_then(|v|v.group.as_ref()?.turn.as_ref()).map(|t|t.input);
        return icon_button("chat-send",s.t(strings::chat_cancel()),'\u{f04d}',36.0,s.sandbox_live(),false)
            .on_press(move |s:&mut State|if scope(s) && s.sandbox_ui.conversation.snapshot().and_then(|v|v.group.as_ref()?.turn.as_ref()).is_some_and(|t|Some(t.input)==input && t.busy()) && let Some(origin)=s.origin(){s.dispatch(Command::CancelGroup(origin));}).build()
            .radius(9.0).fill(c(CONTROL)).hover_fill(c(ACCENT_SOFT));
    }
    if let Some(request)=s.sandbox_ui.conversation.active_request() {
        let origin=s.origin();
        let id=request.metadata.id;
        let can_cancel=s.sandbox_live() && request.snapshot.can_cancel();
        return icon_button("chat-send",s.t(strings::chat_cancel()),'\u{f04d}',36.0,can_cancel,false)
            .on_press(move|s:&mut State| {
                if scope(s) && let Some(o)=s.origin().filter(|o|Some(*o)==origin) && s.sandbox_ui.conversation.active_request().is_some_and(|r|r.metadata.id==id && r.snapshot.can_cancel()) {
                    s.dispatch(Command::Cancel(o,id));
                }
            }).build().radius(9.0).fill(c(CONTROL)).hover_fill(c(ACCENT_SOFT));
    }
    let ui=&s.sandbox_ui;
    let ready=s.inline_speech_partial().is_none()
        && (s.can_send_draft() || (s.sandbox_live() && !ui.composer.rejected() && ((ui.file.is_some() && ui.media_idle()) || (ui.has_preview() && ui.decoded() && !ui.capture_busy() && !ui.message_pending() && ui.change.is_none()))));
    icon_button("chat-send",s.t(strings::chat_send()),'\u{f1d8}',36.0,ready,false)
        .on_press(move |s:&mut State|if scope(s){submit(s)}).build()
        .radius(9.0).fill(c(if ready{ACCENT}else{CONTROL})).hover_fill(c(ACCENT_HOVER))
}

pub(super) fn submit(s: &mut State) {
    if s.group_busy() || s.sandbox_ui.conversation.active_request().is_some() || s.inline_speech_partial().is_some() { return; }
    if let Some(id)=s.sandbox_ui.capture.as_ref().and_then(|v|v.preview_id) { s.commit_capture(id); }
    else if s.sandbox_ui.file.is_some() { s.commit_file(); }
    else { s.send_draft(); }
}
