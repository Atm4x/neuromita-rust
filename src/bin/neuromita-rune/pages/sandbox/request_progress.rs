//! Request-local presentation; accepted messages still come exclusively from Timeline.
use super::{icon_button, local, character_avatar};
use crate::desktop::{settings_kit as sk, state::State, strings, theme::*};
use crate::desktop_common::runtime::Command;
use neuromita::{character::character_definition, presentation::{ConversationSnapshot, GroupPhase, RequestView}, request::{ProcessingStage, RequestOutcome, RequestSource, RequestState, TurnIntent}};
use rune::{El, LoopSpec, Transition, col, el, row};

pub(super) fn latest(snapshot: &ConversationSnapshot) -> Option<&RequestView> {
    if let Some(group)=&snapshot.group {
        let id=group.turn.as_ref()?.request?;
        return snapshot.requests.requests.iter().find(|r|r.metadata.id==id);
    }
    snapshot.requests.requests.iter().rev().find(|r| r.metadata.character_id == snapshot.character && !matches!(r.metadata.intent,TurnIntent::Reply(event) if snapshot.messages.iter().find(|m|m.event_id==event).is_some_and(|m|m.fields.get("participants").and_then(serde_json::Value::as_array).is_some_and(|p|p.len()>2))))
}

pub(super) fn visible(snapshot:&ConversationSnapshot) -> Option<&RequestView> {
    latest(snapshot).filter(|r| {
        if r.snapshot.durable_resolution.is_some() { return false; }
        if matches!(r.snapshot.state,RequestState::Finished(RequestOutcome::Success(_))) { return false; }
        if !r.snapshot.is_resolved() { return true; }
        if let Some(group)=&snapshot.group {return group.turn.as_ref().is_some_and(|turn|matches!(turn.phase,GroupPhase::Failed(_)|GroupPhase::Cancelled));}
        // A terminal presentation belongs to the last turn, not to the entire history.
        // A voice failure may have an accepted reply; keep that reply and its warning together.
        snapshot.messages.last().is_some_and(|last| {
            matches!(r.metadata.intent,TurnIntent::Reply(event) if last.event_id==event)
                || (matches!(r.snapshot.state,RequestState::Finished(RequestOutcome::VoiceGenerationFailed{..}))
                    && last.request_id==Some(r.metadata.id))
        })
    })
}

fn partial_text<'a>(snapshot: &ConversationSnapshot, request: &'a RequestView) -> Option<&'a str> {
    let r = &request.snapshot;
    if !matches!(r.state, RequestState::Processing(_))
        || snapshot.messages.iter().any(|m| m.role == neuromita::timeline::domain::MessageRole::Assistant && m.request_id == Some(request.metadata.id)) {
        return None;
    }
    r.provisional_text().or(r.streamed_text.as_deref()).filter(|text| !text.is_empty())
}

pub(in crate::desktop) fn streaming_content(snapshot: &ConversationSnapshot) -> Option<(neuromita::request::RequestId, &str)> {
    let request = visible(snapshot)?;
    Some((request.metadata.id, partial_text(snapshot, request)?))
}

pub(super) fn active(s: &State) -> Option<&RequestView> {
    latest(s.conversation.as_ref()?).filter(|r| !r.snapshot.is_resolved())
}

fn dots() -> El {
    row().gap(4.0).items_center().children((0..3).map(|i| {
        el().key(format!("thinking-dot-{i}")).size(5.0,5.0).radius(2.5).fill(c(ACCENT_HOVER))
            .looping(LoopSpec::opacity(1.0, i as f64 * 0.13, 0.25, 1.0))
    }))
}

pub(super) fn view(s: &State, snapshot: &ConversationSnapshot) -> Option<El> {
    let request = match visible(snapshot) {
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
    let r = &request.snapshot;
    let id = request.metadata.id;
    let accepted = snapshot.messages.iter().any(|m| m.role == neuromita::timeline::domain::MessageRole::Assistant && m.request_id == Some(id));
    let (status, error, partial) = match &r.state {
        RequestState::Pending => (local(s,"Ожидает…","Waiting…"),None,None),
        RequestState::Processing(stage) => {
            let text = partial_text(snapshot, request);
            let status = match stage {
                ProcessingStage::GeneratingText if text.is_some() => local(s,"Печатает…","Typing…"),
                ProcessingStage::GeneratingText => local(s,"Думает…","Thinking…"),
                ProcessingStage::TextReady{..} => local(s,"Ответ готов…","Response ready…"),
                ProcessingStage::GeneratingVoice{..} => local(s,"Озвучивает…","Generating voice…"),
                ProcessingStage::Accepting{..} => local(s,"Завершает ответ…","Finishing response…"),
            };
            (status,None,text)
        }
        RequestState::Finished(RequestOutcome::Success(_)) => return None,
        RequestState::Finished(RequestOutcome::VoiceGenerationFailed{error,..}) => (local(s,"Не удалось озвучить ответ","Voice generation failed"),Some(error.to_string()),None),
        RequestState::Finished(RequestOutcome::TextGenerationFailed(error)) => (local(s,"Не удалось получить ответ","Response failed"),Some(error.to_string()),None),
        RequestState::Finished(RequestOutcome::InternalError(error)) => (local(s,"Ошибка диалога","Conversation error"),Some(error.to_string()),None),
        RequestState::Cancelled => (local(s,"Ответ остановлен","Response stopped"),None,None),
    };
    let busy = !r.is_resolved();
    let retry = snapshot.group.is_none() && !accepted && request.metadata.source == RequestSource::Presenter && matches!(request.metadata.intent,TurnIntent::Reply(event) if snapshot.messages.last().is_some_and(|m|m.event_id==event)) && matches!(r.state,RequestState::Cancelled | RequestState::Finished(RequestOutcome::TextGenerationFailed(_) | RequestOutcome::InternalError(_)));
    let origin = s.origin();
    let name=s.t(character_definition(request.metadata.character_id).name);
    let mut body = col().min_w(0.0).gap(5.0)
        .child(label(name,12.0,700.0,"#FF8FC8").wrap())
        .child(row().key(if error.is_some(){"sandbox-request-error"}else if busy{"sandbox-request-status"}else{"sandbox-request-stopped"}).items_center().gap(7.0)
            .children(error.as_ref().map(|_|sk::glyph('\u{f071}',12.0,DANGER)))
            .child(label(status,12.0,550.0,if error.is_some(){DANGER}else{MUTED}).wrap())
            .children(busy.then(dots))
            .children(snapshot.group.as_ref().and_then(|g|g.turn.as_ref()).is_some_and(|t|t.retryable && !t.busy()).then(||group_retry_button(s)))
            .children(retry.then(|| icon_button("chat-retry",local(s,"Повторить ответ","Retry response"),'\u{f021}',28.0,s.sandbox_live(),false)
                .on_press(move|s:&mut State|{if let Some(o)=s.origin().filter(|o|Some(*o)==origin){s.dispatch(Command::Retry(o,id));}}))));
    if let Some(tool)=r.tool_activity.as_ref().filter(|_|busy) {
        body=body.child(row().gap(6.0).items_center().child(sk::glyph('\u{f0ad}',12.0,SUBTLE))
            .child(label(format!("{} · {}",if tool.executing{local(s,"Инструмент","Tool")}else{local(s,"Подготовка инструмента","Preparing tool")},tool.name),11.0,500.0,SUBTLE).wrap()));
    }
    if let Some(text)=partial {
        body=body.child(col().key("sandbox-streamed-text").w_fit().min_w(0.0).padding(10.0).radius(12.0).fill(c("#2E1834F4"))
            .border(1.0,c("#FF84BF46")).clip_rounded(12.0).instant_changes()
            .child(label(text,super::messages::font(s),400.0,TEXT).key("sandbox-streamed-label").wrap_anywhere().reveal(0.20).selectable(true)));
    }
    if let Some(error)=error {
        body=body.child(label(error,11.0,400.0,MUTED).key("sandbox-request-error-detail").wrap_anywhere().selectable(true));
    }
    Some(row().key(format!("chat-progress-{}",id.0)).w_full().gap(9.0).items_start().py(5.0)
        .streaming(partial.is_some())
        .transition(Transition::offset(0.0,5.0).combined(Transition::opacity()))
        .child(el().key("chat-progress").size(30.0,30.0).child(character_avatar(s,request.metadata.character_id,30.0)))
        .child(super::messages::bubble_limit(s,body,0.0)).child(spacer()))
}

fn group_retry_button(s: &State) -> El {
    let origin = s.origin();
    icon_button("chat-group-retry",local(s,"Продолжить ответы группы","Resume group replies"),'\u{f021}',28.0,s.sandbox_live(),false)
        .on_press(move |s:&mut State| if let Some(origin)=s.origin().filter(|o|Some(*o)==origin) { s.dispatch(Command::RetryGroup(origin)); })
}

pub(super) fn send_button(s: &State) -> El {
    if s.group_busy() {
        return icon_button("chat-send",s.t(strings::chat_cancel()),'\u{f04d}',36.0,s.sandbox_live(),false)
            .radius(9.0).fill(c(CONTROL)).hover_fill(c(ACCENT_SOFT))
            .on_press(|s:&mut State|if let Some(origin)=s.origin().filter(|_|s.group_busy()){s.dispatch(Command::CancelGroup(origin));});
    }
    if let Some(request)=active(s) {
        let origin=s.origin();
        let id=request.metadata.id;
        let can_cancel=s.sandbox_live() && request.snapshot.can_cancel();
        return icon_button("chat-send",s.t(strings::chat_cancel()),'\u{f04d}',36.0,can_cancel,false)
            .radius(9.0).fill(c(CONTROL)).hover_fill(c(ACCENT_SOFT))
            .on_press(move|s:&mut State| {
                if let Some(o)=s.origin().filter(|o|Some(*o)==origin) && active(s).is_some_and(|r|r.metadata.id==id && r.snapshot.can_cancel()) {
                    s.dispatch(Command::Cancel(o,id));
                }
            });
    }
    let ui=&s.sandbox_ui;
    let ready=s.inline_speech_partial().is_none()
        && (s.can_send_draft() || (s.sandbox_live() && !ui.draft_sync.rejected() && ((ui.file.is_some() && ui.media_idle()) || (ui.has_preview() && ui.decoded() && !ui.capture_busy() && !ui.message_pending() && ui.change.is_none()))));
    icon_button("chat-send",s.t(strings::chat_send()),'\u{f1d8}',36.0,ready,false)
        .radius(9.0).fill(c(if ready{ACCENT}else{CONTROL})).hover_fill(c(ACCENT_HOVER))
        .on_press(|s:&mut State|submit(s))
}

pub(super) fn submit(s: &mut State) {
    if s.group_busy() || active(s).is_some() || s.inline_speech_partial().is_some() { return; }
    if let Some(id)=s.sandbox_ui.capture.as_ref().and_then(|v|v.preview_id) { s.commit_capture(id); }
    else if s.sandbox_ui.file.is_some() { s.commit_file(); }
    else { s.send_draft(); }
}
