use super::super::strings;
use super::super::{
    components::{button, error_panel, header, primary},
    state::{Page, State},
    theme::*,
};
use crate::desktop_common::runtime::Command;
use neuromita::{
    character::{CharacterId, character_definition},
    request::{RequestOutcome, RequestState},
    timeline::domain::MessageRole,
};
use rune::{El, ScrollSpec, TextStyle, col, row, text_input};
pub fn view(s: &State) -> El {
    let mut list = col().key("chat-messages").gap(10.0).w_full().padding(12.0);
    if let Some(snapshot) = &s.conversation {
        if snapshot.messages.is_empty() {
            list = list.child(body(s.t(strings::chat_empty())));
        }
        for message in &snapshot.messages {
            let user = message.role == MessageRole::User;
            let sender = if user {
                s.t(strings::chat_you())
            } else {
                message
                    .speaker
                    .clone()
                    .unwrap_or_else(|| s.t(character_definition(snapshot.character).name))
            };
            let message_row = row().key(message.event_id.0.to_string()).w_full();
            let message_row = if user {
                message_row.justify_end()
            } else {
                message_row.justify_start()
            };
            list = list.child(
                message_row.child(
                    col()
                        .max_w(640.0)
                        .min_w(0.0)
                        .gap(5.0)
                        .padding(14.0)
                        .radius(12.0)
                        .fill(c(if user { ACCENT_SOFT } else { CONTROL }))
                        .border(1.0, c(BORDER))
                        .child(label(sender, 12.0, 650.0, ACCENT_HOVER))
                        .child(label(&message.content, 14.0, 450.0, TEXT).wrap()),
                ),
            );
        }
        if let Some(request) = snapshot
            .requests
            .requests
            .iter()
            .rev()
            .find(|r| r.metadata.character_id == snapshot.character)
        {
            let request_id = request.metadata.id;
            match &request.snapshot.state {
                RequestState::Pending | RequestState::Processing(_) => {
                    list = list.child(
                        panel()
                            .key("chat-progress")
                            .padding(14.0)
                            .gap(9.0)
                            .child(
                                row()
                                    .items_center()
                                    .child(body(s.t(strings::chat_generating())))
                                    .child(spacer())
                                    .child(
                                        button("chat-cancel", s.t(strings::chat_cancel()))
                                            .on_press(move |s: &mut State| {
                                                if let Some(o) = s.origin() {
                                                    s.dispatch(Command::Cancel(o, request_id));
                                                }
                                            }),
                                    ),
                            )
                            .child(
                                label(
                                    request.snapshot.streamed_text.as_deref().unwrap_or(""),
                                    14.0,
                                    450.0,
                                    TEXT,
                                )
                                .wrap(),
                            ),
                    );
                }
                RequestState::Finished(RequestOutcome::VoiceGenerationFailed { error, .. }) => {
                    list = list.child(label(error.to_string(), 12.0, 500.0, DANGER).wrap());
                }
                RequestState::Finished(RequestOutcome::TextGenerationFailed(error)) => {
                    list = list.child(label(error.to_string(), 12.0, 500.0, DANGER).wrap());
                }
                RequestState::Finished(RequestOutcome::InternalError(error)) => {
                    list = list.child(label(error.to_string(), 12.0, 500.0, DANGER).wrap());
                }
                _ => {}
            }
        }
    } else {
        list = list.child(body(s.t(strings::chat_wait())));
    }
    let can_send = s.origin().is_some() && !s.draft.text.trim().is_empty() && !s.preview;
    let mut column =
        col()
            .key("page-sandbox")
            .w_full()
            .h_full()
            .padding(PAGE_PAD)
            .gap(14.0)
            .fill(c(BACKGROUND))
            .child(header(s, Page::Sandbox, s.t(strings::chat_subtitle())))
            .child(
                row()
                    .key("characters")
                    .gap(6.0)
                    .scroll_x()
                    .child(row().gap(6.0).children(CharacterId::ALL.into_iter().map(
                        |character| {
                            let selected = s.selection.is_some_and(|v| v.character == character);
                            button(
                                &format!("character-{}", character.as_str()),
                                s.t(character_definition(character).name),
                            )
                            .h(34.0)
                            .px(9.0)
                            .fill(c(if selected { ACCENT_SOFT } else { CONTROL }))
                            .disabled(s.selection.is_none())
                            .on_press(move |s: &mut State| {
                                if let Some(o) = s.origin() {
                                    s.dispatch(Command::Select(o, character));
                                }
                            })
                        },
                    ))),
            )
            .child(
                panel().key("chat-panel").grow(1.0).min_h(0.0).child(
                    col()
                        .key("chat-scroll")
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec::default())
                        .child(list),
                ),
            )
            .child(
                row()
                    .key("chat-composer")
                    .h(58.0)
                    .gap(10.0)
                    .items_center()
                    .child(
                        text_input(&s.draft, TextStyle::new(15.0, 450.0))
                            .key("chat-input")
                            .grow(1.0)
                            .min_w(0.0)
                            .h(54.0)
                            .padding(12.0)
                            .radius(10.0)
                            .fill(c(CONTROL))
                            .border(1.0, c(BORDER))
                            .color(c(TEXT))
                            .placeholder(s.t(strings::chat_placeholder()), c(MUTED))
                            .single_line()
                            .disabled(s.selection.is_none())
                            .on_edit(|s: &mut State| &mut s.draft)
                            .on_input_change(|s: &mut State, _| s.draft_changed())
                            .on_submit(|s: &mut State, _| s.send_draft()),
                    )
                    .child(
                        primary("chat-send", s.t(strings::chat_send()))
                            .h(54.0)
                            .disabled(!can_send)
                            .on_press(|s: &mut State| s.send_draft()),
                    ),
            );
    if let Some(e) = error_panel(s) {
        column = column.child(e);
    }
    column
}
