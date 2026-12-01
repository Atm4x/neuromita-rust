//! Request-local presentation; accepted messages still come exclusively from Timeline.
use super::{icon_button, local};
use crate::desktop::{settings_kit as sk, state::State, strings, theme::*};
use crate::desktop_common::runtime::Command;
use neuromita::{presentation::{ConversationSnapshot, RequestView}, request::{ProcessingStage, RequestOutcome, RequestSource, RequestState, TurnIntent}};
use rune::{El, LoopSpec, Transition, col, el, row};

pub(super) fn latest(snapshot: &ConversationSnapshot) -> Option<&RequestView> {
    snapshot.requests.requests.iter().rev().find(|r| r.metadata.character_id == snapshot.character)
}

pub(super) fn visible(snapshot:&ConversationSnapshot) -> Option<&RequestView> {
    latest(snapshot).filter(|r| r.snapshot.durable_resolution.is_none()
        && !matches!(r.snapshot.state,RequestState::Finished(RequestOutcome::Success(_)))
        && (!r.snapshot.is_resolved() || !matches!(r.metadata.intent,TurnIntent::Reply(event) if !snapshot.messages.iter().any(|m|m.event_id==event))))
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
    let request = visible(snapshot)?;
    let r = &request.snapshot;
    let id = request.metadata.id;
    let accepted = snapshot.messages.iter().any(|m| m.role == neuromita::timeline::domain::MessageRole::Assistant && m.request_id == Some(id));
    let (status, error, partial) = match &r.state {
        RequestState::Pending => (local(s,"Ожидает…","Waiting…"),None,None),
        RequestState::Processing(stage) => {
            let text = if accepted { None } else { r.provisional_text().or(r.streamed_text.as_deref()).filter(|v| !v.is_empty()) };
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
    let retry = !accepted && request.metadata.source == RequestSource::Presenter && matches!(request.metadata.intent,TurnIntent::Reply(event) if snapshot.messages.last().is_some_and(|m|m.event_id==event)) && matches!(r.state,RequestState::Cancelled | RequestState::Finished(RequestOutcome::TextGenerationFailed(_) | RequestOutcome::InternalError(_)));
    let origin = s.origin();
    let mut body = col().min_w(0.0).max_w(600.0).gap(6.0)
        .child(row().items_center().gap(8.0)
            .child(label(status,12.0,550.0,if error.is_some(){DANGER}else{MUTED}).wrap())
            .children(busy.then(dots))
            .children(retry.then(|| icon_button("chat-retry",local(s,"Повторить ответ","Retry response"),'\u{f021}',28.0,s.sandbox_live(),false)
                .on_press(move|s:&mut State|{if let Some(o)=s.origin().filter(|o|Some(*o)==origin){s.dispatch(Command::Retry(o,id));}}))));
    if let Some(tool)=r.tool_activity.as_ref().filter(|_|busy) {
        body=body.child(row().gap(6.0).items_center().child(sk::glyph('\u{f0ad}',12.0,SUBTLE))
            .child(label(format!("{} · {}",if tool.executing{local(s,"Инструмент","Tool")}else{local(s,"Подготовка инструмента","Preparing tool")},tool.name),11.0,500.0,SUBTLE).wrap()));
    }
    if let Some(text)=partial {
        body=body.child(col().key("sandbox-streamed-text").w_fit().min_w(0.0).padding(10.0).radius(12.0).fill(c("#2E1834F4"))
            .border(1.0,c("#FF84BF46")).animate_layout().child(label(text,14.0,400.0,TEXT).wrap().selectable(true)));
    }
    if let Some(error)=error {
        body=body.child(label(error,12.0,400.0,MUTED).wrap().selectable(true));
    }
    Some(row().key("chat-progress").w_full().gap(9.0).items_start().py(5.0)
        .transition(Transition::offset(0.0,5.0).combined(Transition::opacity()))
        .children(s.assets.portrait(snapshot.character,30.0))
        .child(body).child(spacer()))
}

pub(super) fn send_button(s: &State) -> El {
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
    let ready=s.can_send_draft() || (s.sandbox_live() && !ui.draft_sync.rejected() && ((ui.file.is_some() && ui.media_idle()) || (ui.has_preview() && ui.decoded() && !ui.capture_busy() && !ui.message_pending() && ui.change.is_none())));
    icon_button("chat-send",s.t(strings::chat_send()),'\u{f1d8}',36.0,ready,false)
        .radius(9.0).fill(c(if ready{ACCENT}else{CONTROL})).hover_fill(c(ACCENT_HOVER))
        .on_press(|s:&mut State|submit(s))
}

pub(super) fn submit(s: &mut State) {
    if active(s).is_some() { return; }
    if let Some(id)=s.sandbox_ui.capture.as_ref().and_then(|v|v.preview_id) { s.commit_capture(id); }
    else if s.sandbox_ui.file.is_some() { s.commit_file(); }
    else { s.send_draft(); }
}
