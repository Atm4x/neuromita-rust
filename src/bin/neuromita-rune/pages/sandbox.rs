use super::super::strings;
use super::super::{
    components::{button, error_panel, header, primary},
    state::{Page, State},
    theme::*,
};
use crate::desktop_common::{capture::Action, runtime::Command};
use neuromita::{
    character::{CharacterId, character_definition},
    request::{RequestOutcome, RequestState},
    timeline::domain::MessageRole,
};
use rune::{El, FileDialogOptions, ScrollSpec, SurfaceFit, TextStyle, col, el, row, text_input};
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
    let can_send = s.can_send_draft();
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
            .child(media_controls(s))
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
                            .disabled(!s.sandbox_live())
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

fn local(s: &State, ru: &str, en: &str) -> String {
    if s.locale.as_str() == "ru" {
        ru.into()
    } else {
        en.into()
    }
}

fn media_controls(s: &State) -> El {
    let ui = &s.sandbox_ui;
    let live = s.sandbox_live();
    let idle = ui.media_idle();
    let title = local(s, "Выберите файл", "Choose file");
    let mut group = col().key("sandbox-media").w_full().gap(6.0).child(
        row()
            .gap(8.0)
            .items_center()
            .child(
                button(
                    "sandbox-file-picker",
                    local(s, "Прикрепить файл", "Attach file"),
                )
                .h(32.0)
                .disabled(!live || !idle)
                .on_press_tx(move |s: &mut State, tx| {
                    if !s.sandbox_live() || !s.sandbox_ui.media_idle() {
                        return;
                    }
                    let Some(origin) = s.origin() else {
                        return;
                    };
                    tx.open_file(
                        FileDialogOptions {
                            title: title.clone(),
                            ..Default::default()
                        },
                        move |s: &mut State, result, _| {
                            if s.origin() != Some(origin) || s.page != Page::Sandbox {
                                return;
                            }
                            match result {
                                Ok(Some(path)) => s.stage_file(origin, path),
                                Ok(None) => {}
                                Err(e) => s.error = Some(e.to_string()),
                            }
                        },
                    );
                }),
            )
            .child(
                button(
                    "sandbox-toggle-capture",
                    local(s, "Экран / камера", "Screen / camera"),
                )
                .h(32.0)
                .fill(c(if ui.capture_open {
                    ACCENT_SOFT
                } else {
                    CONTROL
                }))
                .on_press(|s: &mut State| s.sandbox_ui.capture_open = !s.sandbox_ui.capture_open),
            )
            .child(spacer()),
    );
    if let Some(path) = &ui.file {
        let name = std::path::Path::new(path)
            .file_name()
            .and_then(|v| v.to_str())
            .unwrap_or(path);
        group = group.child(
            row()
                .key("sandbox-file-staged")
                .items_center()
                .gap(8.0)
                .child(
                    label(name, 13.0, 500.0, TEXT)
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                )
                .child(
                    button("sandbox-file-discard", local(s, "Убрать", "Remove"))
                        .h(32.0)
                        .disabled(!idle)
                        .on_press(|s: &mut State| {
                            if s.sandbox_ui.media_idle() {
                                s.sandbox_ui.file = None;
                            }
                        }),
                )
                .child(
                    primary(
                        "sandbox-file-commit",
                        local(s, "Добавить в диалог", "Add to conversation"),
                    )
                    .h(32.0)
                    .disabled(!live || !idle)
                    .on_press(|s: &mut State| s.commit_file()),
                ),
        );
    }
    if ui.capture_open || ui.capture_busy() || ui.has_preview() {
        group = group.child(capture_panel(s));
    }
    group
}

fn capture_panel(s: &State) -> El {
    let ui = &s.sandbox_ui;
    let mut panel = panel()
        .key("sandbox-capture")
        .w_full()
        .padding(8.0)
        .gap(6.0);
    let Some(view) = &ui.capture else {
        return panel.child(body(local(
            s,
            "Ожидание службы захвата",
            "Waiting for capture service",
        )));
    };
    let live = s.sandbox_live();
    let ready = live && view.available && ui.media_idle() && ui.file.is_none();
    if !view.available {
        panel = panel.child(label(
            local(
                s,
                "Нативный захват недоступен",
                "Native capture unavailable",
            ),
            12.0,
            500.0,
            MUTED,
        ));
    }
    let counts = row()
        .gap(4.0)
        .items_center()
        .child(label(local(s, "Кадры", "Frames"), 12.0, 500.0, MUTED))
        .children(
            (1..=neuromita::video_capture::MAX_CAPTURE_FRAMES).map(|count| {
                button(&format!("sandbox-capture-count-{count}"), count.to_string())
                    .h(30.0)
                    .px(8.0)
                    .fill(c(if ui.count == count {
                        ACCENT_SOFT
                    } else {
                        CONTROL
                    }))
                    .disabled(!ready)
                    .on_press(move |s: &mut State| {
                        if s.sandbox_ui.media_idle() {
                            s.sandbox_ui.count = count;
                        }
                    })
            }),
        );
    let sources = row()
        .gap(6.0)
        .items_center()
        .child(counts)
        .child(
            button(
                "sandbox-screen-grab",
                local(s, "Снять экран", "Capture screen"),
            )
            .h(32.0)
            .disabled(!ready)
            .on_press(|s: &mut State| s.capture_action(Action::Screen(s.sandbox_ui.count))),
        )
        .child(
            button(
                "sandbox-list-cameras",
                local(s, "Найти камеры", "Find cameras"),
            )
            .h(32.0)
            .disabled(!ready)
            .on_press(|s: &mut State| s.capture_action(Action::ListCameras)),
        );
    panel = panel.child(row().w_full().scroll_x().child(sources));
    if !view.cameras.is_empty() {
        let inventory = view.camera_inventory;
        let cameras =
            row()
                .gap(6.0)
                .children(view.cameras.iter().enumerate().map(|(index, camera)| {
                    button(&format!("sandbox-camera-{index}"), camera.clone())
                        .h(32.0)
                        .disabled(!ready)
                        .on_press(move |s: &mut State| {
                            s.capture_action(Action::Camera(inventory, index, s.sandbox_ui.count))
                        })
                }));
        panel = panel.child(row().w_full().scroll_x().child(cameras));
    }
    if ui.capture_busy() {
        panel = panel.child(
            row()
                .items_center()
                .gap(8.0)
                .child(body(local(
                    s,
                    "Захват выполняется…",
                    "Capture in progress…",
                )))
                .child(spacer())
                .child(
                    button("sandbox-capture-cancel", local(s, "Отмена", "Cancel"))
                        .h(32.0)
                        .disabled(!live || ui.message_pending())
                        .on_press(|s: &mut State| s.capture_action(Action::Discard)),
                ),
        );
    }
    if let Some(id) = view.preview_id {
        let thumbnails = row()
            .gap(6.0)
            .children(ui.images.iter().enumerate().map(|(i, image)| {
                let item = el()
                    .key(format!("sandbox-capture-preview-{i}"))
                    .size(120.0, 78.0)
                    .radius(6.0)
                    .fill(c(CONTROL))
                    .clip_rounded(6.0);
                if image.error().is_some() {
                    item.center().child(label(
                        local(s, "Ошибка JPEG", "JPEG error"),
                        11.0,
                        500.0,
                        DANGER,
                    ))
                } else {
                    item.pixels_fit(image.pixels(), SurfaceFit::Fit)
                }
            }));
        panel = panel
            .child(row().w_full().scroll_x().child(thumbnails))
            .child(
                row()
                    .items_center()
                    .gap(8.0)
                    .child(spacer())
                    .child(
                        button(
                            "sandbox-capture-discard",
                            local(s, "Удалить кадры", "Discard frames"),
                        )
                        .h(32.0)
                        .disabled(!live || ui.message_pending())
                        .on_press(|s: &mut State| s.capture_action(Action::Discard)),
                    )
                    .child(
                        primary(
                            "sandbox-capture-commit",
                            local(s, "Добавить кадры", "Attach frames"),
                        )
                        .h(32.0)
                        .disabled(
                            !live || ui.message_pending() || ui.capture_busy() || !ui.decoded(),
                        )
                        .on_press(move |s: &mut State| s.commit_capture(id)),
                    ),
            );
    }
    if !view.status.is_empty() {
        panel = panel.child(label(&view.status, 12.0, 500.0, DANGER).wrap());
    }
    panel
}
