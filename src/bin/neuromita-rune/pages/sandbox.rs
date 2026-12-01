use super::super::strings;
use super::super::{
    components::{button, error_panel, primary},
    state::{Page, State},
    theme::*,
};
use crate::desktop_common::{capture::Action, runtime::Command};
use neuromita::{
    character::character_definition,
    request::{RequestOutcome, RequestState},
};
use rune::{El, FileDialogOptions, ScrollSpec, SurfaceFit, TextStyle, col, el, row, text_input};
mod inspector;
mod messages;
mod message_media;
mod structured_effects;

use super::super::{sandbox_state::{ChangeKind, ChangePhase}, settings_kit as sk};
use neuromita::audio::controller::SpeechSessionPhase;

pub(super) fn icon_button(key: &str, title: String, icon: char, size: f32, enabled: bool, selected: bool) -> El {
    el().key(key).role("button").label(&title).help(title).focusable(enabled).disabled(!enabled)
        .size(size,size).center().radius(10.0).fill(c(if selected {ACCENT_SOFT}else{TRANSPARENT}))
        .hover_fill(c(SETTINGS_BUTTON_HOVER)).focus_ring(2.0,1.0,c(ACCENT))
        .child(sk::glyph(icon, if size >= 40.0 {18.0}else{14.0}, if enabled {ICON}else{SUBTLE}))
}

fn header_bar(s: &State) -> El {
    row().key("sandbox-header").w_full().min_h(32.0).gap(8.0).items_center()
        .child(sk::glyph('\u{f0c3}',19.0,SETTINGS_HERO_ICON))
        .child(label("Sandbox",22.0,750.0,TEXT))
        .child(spacer())
        .child(icon_button("sandbox-header-guide",s.t(strings::ref_sandbox_header_guide()),'\u{f05a}',28.0,s.sandbox_live() && !s.guide_pending,false)
            .on_press(|s: &mut State| s.guide_change(neuromita::onboarding::GuideChange::MarkIncomplete)))
        .child(inspector::trigger(s))
}

fn conversation_strip(s: &State, layer: &mut Vec<El>) -> El {
    let live = s.sandbox_live();
    let can_clear = live && s.conversation.is_some() && s.sandbox_ui.media_idle() && s.sandbox_ui.file.is_none();
    row().key("sandbox-conversation-strip").w_full().min_h(36.0).gap(8.0).items_center()
        .child(inspector::character_choice(s,layer).w(176.0))
        .child(row().key("sandbox-active-model").grow(1.0).max_w(420.0).min_w(0.0).h(32.0).gap(6.0).items_center().px(9.0)
            .radius(8.0).fill(c(SETTINGS_FIELD)).border(1.0,c(SETTINGS_FIELD_BORDER)).hover_fill(c(SETTINGS_BUTTON_HOVER))
            .role("button").focusable(s.selection.is_some()).help(local(s,"Настройки пресета персонажа","Character preset settings"))
            .child(sk::glyph('\u{f1b3}',12.0,MUTED))
            .child(label(inspector::model_name(s),12.0,550.0,TEXT).grow(1.0).min_w(0.0).truncate())
            .on_press(|s: &mut State|s.sandbox_open_character_settings(false)))
        .child(spacer())
        .child(icon_button("sandbox-history",local(s,"История","History"),'\u{f1c0}',30.0,live,false)
            .on_press(|s: &mut State|s.sandbox_open_character_settings(true)))
        .child(icon_button("sandbox-refresh",local(s,"Обновить","Refresh"),'\u{f021}',30.0,live,false)
            .on_press(|s: &mut State| { if s.sandbox_live() {s.dispatch(Command::Refresh);} }))
        .child(icon_button("sandbox-clear",local(s,"Очистить чат","Clear chat"),'\u{f1f8}',30.0,can_clear,false)
            .on_press(|s: &mut State|s.sandbox_change(ChangeKind::Clear)))
}

fn file_button(s: &State) -> El {
    let title=local(s,"Выберите файл","Choose file");
    icon_button("sandbox-file-picker",local(s,"Прикрепить файл","Attach file"),'\u{f0c6}',32.0,s.sandbox_live() && s.sandbox_ui.media_idle(),s.sandbox_ui.file.is_some())
        .on_press_tx(move |s: &mut State, tx| {
            if !s.sandbox_live() || !s.sandbox_ui.media_idle() {return;}
            let Some(origin)=s.origin() else{return;};
            tx.open_file(FileDialogOptions{title:title.clone(),..Default::default()}, move |s: &mut State,result,_| {
                if s.origin()!=Some(origin) || s.page!=Page::Sandbox{return;}
                match result {Ok(Some(path))=>s.stage_file(origin,path),Ok(None)=>{},Err(e)=>s.error=Some(e.to_string())}
            });
        })
}

fn composer(s: &State) -> El {
    let live=s.sandbox_live();
    let mic=&s.asr_ui.session.phase;
    let mic_active=*mic==SpeechSessionPhase::Listening;
    let mic_enabled=live && !matches!(mic,SpeechSessionPhase::Starting|SpeechSessionPhase::Stopping)
        && (mic_active || s.settings.as_ref().is_some_and(|v|v.values.speech.asr.enabled));
    let input=text_input(&s.draft,TextStyle::new(14.0,450.0))
        .key("chat-input").label(local(s,"Сообщение","Message")).w_full().min_w(0.0).min_h(36.0).padding(5.0).color(c(TEXT))
        .placeholder(local(s,"Напиши что-нибудь Мите…","Write something to Mita…"),c(MUTED))
        .disabled(!live || s.sandbox_ui.message_pending()).on_edit(|s: &mut State|&mut s.draft).on_input_change(|s: &mut State,_|s.draft_changed())
        .on_key(|s: &mut State, ev,_| {
            if ev.key==rune::Key::Enter && !ev.mods.shift && !ev.mods.ctrl && !ev.mods.cmd && !ev.mods.alt {
                s.send_draft();true
            }else{false}
        });
    let controls = row().w_full().min_h(36.0).items_center().gap(4.0)
        .child(file_button(s))
        .child(icon_button("sandbox-toggle-capture",local(s,"Экран / камера","Screen / camera"),'\u{f030}',32.0,live,s.sandbox_ui.capture_open)
            .on_press(|s: &mut State|s.sandbox_ui.capture_open=!s.sandbox_ui.capture_open))
        .child(icon_button("sandbox-microphone",local(s,if mic_active{"Остановить голосовой ввод"}else{"Начать голосовой ввод"},if mic_active{"Stop voice input"}else{"Start voice input"}),'\u{f130}',32.0,mic_enabled,mic_active)
            .on_press(|s: &mut State| {
                if s.sandbox_live() && let Some(origin)=s.origin() {
                    let phase=&s.asr_ui.session.phase;
                    if *phase==SpeechSessionPhase::Listening {s.dispatch(Command::ChatSpeechToggle(origin,false));}
                    else if matches!(phase,SpeechSessionPhase::Stopped|SpeechSessionPhase::Failed) && s.settings.as_ref().is_some_and(|v|v.values.speech.asr.enabled) {s.dispatch(Command::ChatSpeechToggle(origin,true));}
                }
            }))
        .children(s.sandbox_ui.draft_sync.rejected().then(|| icon_button("sandbox-draft-retry",local(s,"Повторить синхронизацию черновика","Retry draft sync"),'\u{f021}',32.0,live,false)
            .on_press(|s: &mut State|s.draft_changed())))
        .child(spacer())
        .child(label("Shift + Enter",10.0,450.0,SUBTLE).truncate())
        .child(icon_button("chat-send",s.t(strings::chat_send()),'\u{f1d8}',36.0,s.can_send_draft(),false)
            .radius(9.0).fill(c(if s.can_send_draft(){ACCENT}else{CONTROL})).hover_fill(c(ACCENT_HOVER))
            .on_press(|s: &mut State|s.send_draft()));
    col().key("chat-composer").w_full().gap(3.0).padding(8.0).radius(11.0)
        .fill(c(PANEL)).border(1.0,c(if mic_active{ACCENT_BORDER}else{BORDER}))
        .child(rune::auto_grow(input,1,4).max_h(80.0).min_h(36.0))
        .child(controls)
}

fn confirmation(s: &State) -> Option<El> {
    let flow=s.sandbox_ui.change?;
    let title=match flow.kind {ChangeKind::Clear=>local(s,"Очистить чат?","Clear chat?"),ChangeKind::Reset=>local(s,"Сбросить контекст персонажа?","Reset character context?"),ChangeKind::Hide(_)=>local(s,"Удалить сообщение?","Delete message?"),ChangeKind::Revise(_)=>local(s,"Сохранить изменения сообщения?","Save message changes?")};
    let detail=match flow.phase {
        ChangePhase::Preview=>local(s,"Подготовка операции…","Preparing operation…"),
        ChangePhase::Confirm(count)=>format!("{}: {count}",local(s,"Сообщений в предварительном просмотре","Messages in preview")),
        ChangePhase::Finishing{..}=>local(s,"Ожидание результата Core…","Waiting for Core…"),
    };
    Some(panel().key("sandbox-confirmation").w_full().padding(10.0).gap(6.0).border(1.0,c(DANGER))
        .child(label(title,13.0,700.0,TEXT)).child(sk::hint(detail))
        .children(matches!(flow.kind,ChangeKind::Hide(_)).then(||sk::hint(local(s,"Сообщение скрывается только для выбранного персонажа. Исходное событие сохраняется.","The message is hidden only for the selected character. The original event is retained."))))
        .child(row().gap(8.0).child(spacer())
            .child(sk::button_enabled("sandbox-change-abort",local(s,"Отмена","Cancel"),None,false,!matches!(flow.phase,ChangePhase::Finishing{..})).h(32.0).on_press(|s: &mut State|s.sandbox_decide_change(false)))
            .child(sk::button_enabled("sandbox-change-confirm",local(s,"Подтвердить","Confirm"),None,true,matches!(flow.phase,ChangePhase::Confirm(_))).h(32.0).on_press(|s: &mut State|s.sandbox_decide_change(true)))))
}

pub fn view(s: &State) -> El {
    let mut layer=Vec::new();
    let empty = is_empty_conversation(s);
    let centered = empty && s.sandbox_ui.media_idle() && !s.sandbox_ui.capture_open && s.sandbox_ui.file.is_none() && s.error.is_none();
    let chat=col().key("sandbox-chat-host").w_full().max_w(980.0).grow(1.0).min_w(0.0).min_h(0.0).gap(10.0)
        .child(conversation_strip(s,&mut layer))
        .child(chat_history(s,&mut layer,empty,centered))
        .children(confirmation(s))
        .children(error_panel(s))
        .children(media_controls(s))
        .child(composer(s))
        .children(centered.then(||el().key("sandbox-empty-bottom-space").grow(1.0).min_h(0.0)));
    inspector::overlay(s,&mut layer);
    messages::edit_dialog(s,&mut layer);
    messages::image_dialog(s,&mut layer);
    let page=col().key("page-sandbox").w_full().h_full().fill(c(BACKGROUND)).px(24.0).py(16.0).gap(12.0).items_center()
        .child(header_bar(s))
        .child(chat);
    rune_kit::root(super::super::shell(s,page),layer)
}

fn empty_conversation(s: &State, centered: bool) -> El {
    let selected = s.selection.map(|selection| selection.character);
    let name = selected.map(|id| s.t(character_definition(id).name)).unwrap_or_else(||local(s,"Мита","Mita"));
    let portrait = el().size(82.0,82.0).radius(41.0).fill(c(ACCENT_SOFT)).border(1.0,c(ACCENT_BORDER)).center()
        .children(selected.and_then(|id|s.assets.portrait(id,72.0)));
    let voice_enabled = s.settings.as_ref().is_some_and(|v|v.values.speech.asr.enabled);
    let layout = col().key("sandbox-empty-state").w_full().grow(1.0).min_h(0.0).items_center().gap(9.0).padding(8.0);
    let layout = if centered { layout.justify_end().pb(14.0) } else { layout.justify_center() };
    layout
        .child(portrait)
        .child(label(name,23.0,700.0,TEXT))
        .child(label(local(s,"Начните разговор","Start a conversation"),14.0,450.0,MUTED))
        .child(label(if voice_enabled { local(s,"Напишите сообщение или воспользуйтесь голосовым вводом.","Write a message or use voice input.") } else { local(s,"Напишите сообщение, чтобы начать диалог.","Write a message to start the dialogue.") },12.0,400.0,SUBTLE).wrap())
}

fn is_empty_conversation(s: &State) -> bool {
    s.conversation.as_ref().is_some_and(|snapshot| {
        snapshot.messages.is_empty() && snapshot.requests.requests.iter().rev()
            .find(|r| r.metadata.character_id == snapshot.character)
            .is_none_or(|r| !matches!(r.snapshot.state,
                RequestState::Pending | RequestState::Processing(_) |
                RequestState::Finished(RequestOutcome::VoiceGenerationFailed { .. } |
                    RequestOutcome::TextGenerationFailed(_) | RequestOutcome::InternalError(_))))
    })
}

fn chat_history(s: &State, layer: &mut Vec<El>, empty: bool, centered: bool) -> El {
    if empty {
        return col().key("chat-scroll").w_full().grow(1.0).min_h(0.0).child(empty_conversation(s,centered));
    }
    let mut host = col().key(format!("sandbox-history-{}-{}", s.selection.map_or(0, |v| v.revision), s.conversation.as_ref().map_or(0, |v| v.selection.generation)))
        .w_full().grow(1.0).min_h(0.0).clip_rounded(0.0)
        .child(col().key("chat-scroll").w_full().grow(1.0).min_h(0.0)
            .scroll(ScrollSpec { stick_bottom: true }).scroll_anchor()
            .on_at_bottom_if(|s: &mut State, at| {
                let changed = s.sandbox_ui.chat_at_bottom != at;
                s.sandbox_ui.chat_at_bottom = at;
                changed
            })
            .child(messages(s,layer)));
    if !s.sandbox_ui.chat_at_bottom {
        host = host.child(icon_button("sandbox-jump-latest", local(s,"К последнему сообщению","Jump to latest"), '\u{f107}', 36.0, true, false)
            .pin(None,None,Some(12.0),Some(12.0)).fill(c(CONTROL)).border(1.0,c(BORDER))
            .on_press_tx(|_: &mut State, tx| tx.scroll_to_bottom("chat-scroll")));
    }
    host
}

fn messages(s: &State, layer: &mut Vec<El>) -> El {
    let mut list = col().key("chat-messages").gap(10.0).w_full().py(12.0).px(2.0);
    if let Some(snapshot) = &s.conversation {
        let start = s.sandbox_ui.history.start(snapshot.messages.len());
        if start > 0 {
            let anchor = snapshot.messages[start].event_id.0.to_string();
            list = list.child(sk::button("sandbox-older",local(s,"Показать предыдущие сообщения","Show earlier messages"),Some('\u{f106}'),false)
                .w_full().h(32.0).no_scroll_anchor().on_press_tx(move |s: &mut State,tx| {
                    tx.keep_on_screen(&anchor);
                    s.sandbox_ui.history.reveal_older();
                }));
        }
        for message in &snapshot.messages[start..] {
            list = list.child(messages::view(s,snapshot,message,layer));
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
    list
}


fn local(s: &State, ru: &str, en: &str) -> String {
    if s.locale.as_str() == "ru" {
        ru.into()
    } else {
        en.into()
    }
}

fn media_controls(s: &State) -> Option<El> {
    let ui=&s.sandbox_ui;
    if ui.file.is_none() && !ui.capture_open && !ui.capture_busy() && !ui.has_preview() { return None; }
    let live=s.sandbox_live();
    let idle=ui.media_idle();
    let mut group=col().key("sandbox-media").w_full().gap(6.0);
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
                    .disabled(!live || !idle || ui.draft_sync.rejected())
                    .on_press(|s: &mut State| s.commit_file()),
                ),
        );
    }
    if ui.capture_open || ui.capture_busy() || ui.has_preview() {
        group = group.child(capture_panel(s));
    }
    Some(col().key("sandbox-media-scroll").w_full().max_h(180.0).min_h(0.0)
        .scroll(ScrollSpec::default()).child(group))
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
                            !live || ui.message_pending() || ui.capture_busy() || !ui.decoded() || ui.draft_sync.rejected(),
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
