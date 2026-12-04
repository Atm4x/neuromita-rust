use super::super::strings;
use super::super::{
    components::{button, error_panel},
    state::{Page, State},
    theme::*,
};
use crate::desktop_common::{capture::{Action, BufferSource, ANALYSIS_INTERVALS_SECS}, runtime::{ChatOrigin, Command}};
use neuromita::character::{CharacterId, character_definition};
use rune::{El, FileDialogOptions, ScrollFade, ScrollSpec, SurfaceFit, TextStyle, col, el, row, text_input};
mod inspector;
mod messages;
mod message_media;
mod structured_effects;
mod request_progress;
pub(in crate::desktop) use request_progress::streaming_content;
mod participants;

use super::super::{sandbox_state::{ChangeKind, ChangePhase}, settings_kit as sk};
use neuromita::audio::controller::SpeechSessionPhase;

pub(super) fn icon_button(key: &str, title: String, icon: char, size: f32, enabled: bool, selected: bool) -> El {
    el().key(key).role("button").label(&title).help(title).focusable(enabled).disabled(!enabled)
        .size(size,size).center().radius(10.0).fill(c(if selected {ACCENT_SOFT}else{TRANSPARENT}))
        .hover_fill(c(SETTINGS_BUTTON_HOVER)).focus_ring(2.0,1.0,c(ACCENT))
        .child(sk::static_glyph(icon, if size >= 40.0 {18.0}else{14.0}, if enabled {ICON}else{SUBTLE}))
}

pub(super) fn letter_avatar(name: &str, size: f32, background: &str, ink: &str) -> El {
    let letter = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect::<String>()).unwrap_or_else(|| "?".into());
    el().size(size,size).radius(size/2.0).fill(c(background)).center()
        .child(label(letter,(size*0.42).max(10.0),700.0,ink))
}

pub(super) fn character_avatar(s:&State, id:CharacterId, size:f32)->El {
    s.assets.portrait(id,size).unwrap_or_else(||letter_avatar(&s.t(character_definition(id).name),size,"#63364F","#FFE0F1"))
}

fn header_bar(s: &State, layer: &mut Vec<El>) -> El {
    let model = inspector::model_name(s);
    row().key("sandbox-header").w_full().h(42.0).gap(12.0).items_center()
        .child(row().grow(1.0).min_w(0.0).items_center().gap(8.0)
            .child(sk::glyph('\u{f0c3}',19.0,SETTINGS_HERO_ICON))
            .child(label(s.t(strings::nav_sandbox()),22.0,750.0,TEXT).truncate()))
        .child(inspector::character_choice(s,layer).w(176.0))
        .child(row().grow(1.0).min_w(0.0).gap(12.0).items_center().justify_end()
            .child(col().key("sandbox-active-model").grow(1.0).min_w(0.0).gap(2.0).items_end()
                .child(label(local(s,"Модель","Model"),10.0,450.0,SUBTLE))
                .child(label(&model,12.0,550.0,MUTED).max_w(320.0).w_full().truncate().help(model).align(rune::Align::End)))
            .child(inspector::trigger(s)))
}

fn file_button(s: &State) -> El {
    let title=local(s,"Выберите файл","Choose file");
    icon_button("sandbox-file-picker",local(s,"Прикрепить файл","Attach file"),'\u{f0c6}',32.0,s.sandbox_live() && !s.group_busy() && s.sandbox_ui.media_idle(),s.sandbox_ui.file.is_some())
        .on_press_tx(move |s: &mut State, tx| {
            if !s.sandbox_live() || s.group_busy() || !s.sandbox_ui.media_idle() {return;}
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
        .on_input_key(|s: &mut State, ev,tx| {
            if ev.key==rune::Key::Enter && !ev.mods.shift && !ev.mods.ctrl && !ev.mods.cmd && !ev.mods.alt {
                if !tx.key_repeat() {
                    request_progress::submit(s);
                }
                true
            }else{false}
        });
    let controls = row().w_full().min_h(36.0).items_center().gap(4.0)
        .child(file_button(s))
        .child(icon_button("sandbox-toggle-capture",local(s,"Экран / камера","Screen / camera"),'\u{f030}',32.0,live && !s.group_busy(),s.sandbox_ui.capture_open)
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
        .children(s.sandbox_ui.buffering().then(|| button("sandbox-stop-buffers",local(s,"Стоп захват","Stop capture")).h(28.0).on_press(|s: &mut State| s.capture_action(Action::StopBuffers))))
        .children((s.settings.as_ref().is_some_and(|v|v.values.capture.auto_attach_screen) && s.sandbox_ui.file.is_none() && !s.sandbox_ui.has_preview()).then(|| label(local(s,if s.sandbox_ui.auto_send_ticket().is_some(){"Получение снимка…"}else{"Снимок при отправке"},if s.sandbox_ui.auto_send_ticket().is_some(){"Capturing screenshot…"}else{"Screenshot on send"}),10.0,500.0,ACCENT_HOVER).key("sandbox-auto-attach-indicator").truncate()))
        .children(s.sandbox_ui.auto_send_ticket().map(|ticket|icon_button("sandbox-auto-attach-cancel",local(s,"Отменить отправку снимка","Cancel screenshot send"),'\u{f00d}',28.0,live,false).on_press(move|s:&mut State|{if s.sandbox_ui.auto_send_ticket()==Some(ticket) && let Some(origin)=s.origin(){s.dispatch(Command::CancelScreenSend(origin,ticket));}})))
        .child(label("Shift + Enter",10.0,450.0,SUBTLE).truncate())
        .child(request_progress::send_button(s));
    let input_box=col().key("chat-composer").w_full().gap(3.0).padding(8.0).radius(11.0)
        .fill(c(PANEL)).border(1.0,c(if mic_active{ACCENT_BORDER}else{BORDER}))
        .children(s.asr_ui.partial.as_ref().filter(|p| mic_active && !p.text.is_empty() && s.origin() == Some(ChatOrigin { character: p.character, selection_revision: p.selection_revision })).map(|p|
            col().key("sandbox-asr-partial").w_full().gap(4.0).padding(7.0).radius(7.0).fill(c(SIDEBAR))
                .child(row().gap(6.0).items_center().child(sk::glyph('\u{f130}',12.0,ACCENT)).child(label(local(s,"Распознавание · предварительный текст","Recognizing · partial transcript"),11.0,600.0,ACCENT)))
                .child(label(&p.text,13.0,450.0,MUTED).wrap())))
        .child(rune::auto_grow(input,1,4).max_h(80.0).min_h(36.0))
        .child(controls);
    let media=media_controls(s);
    let has_media=media.is_some();
    col().key("sandbox-composer-stack").w_full().max_w(780.0).min_w(0.0).gap(0.0).radius(12.0)
        .fill(c(if has_media{SIDEBAR}else{TRANSPARENT}))
        .border(1.0,c(if has_media{BORDER}else{TRANSPARENT}))
        .children(media.map(|v|col().w_full().px(9.0).pt(7.0).pb(4.0).child(v)))
        .child(input_box)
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
        .children(matches!(flow.kind,ChangeKind::Hide(_)).then(||sk::hint(if s.group_mode(){local(s,"Сообщение скрывается для участников текущего диалога. Исходное событие сохраняется.","The message is hidden for current participants. The original event is retained.")}else{local(s,"Сообщение скрывается только для выбранного персонажа. Исходное событие сохраняется.","The message is hidden only for the selected character. The original event is retained.")})))
        .child(row().gap(8.0).child(spacer())
            .child(sk::button_enabled("sandbox-change-abort",local(s,"Отмена","Cancel"),None,false,!matches!(flow.phase,ChangePhase::Finishing{..})).h(32.0).on_press(|s: &mut State|s.sandbox_decide_change(false)))
            .child(sk::button_enabled("sandbox-change-confirm",local(s,"Подтвердить","Confirm"),None,true,matches!(flow.phase,ChangePhase::Confirm(_))).h(32.0).on_press(|s: &mut State|s.sandbox_decide_change(true)))))
}

pub fn view(s: &State) -> El {
    let mut layer=Vec::new();
    let empty = is_empty_conversation(s);
    let centered = empty && s.sandbox_ui.media_idle() && !s.sandbox_ui.capture_open && !s.sandbox_ui.buffering() && s.sandbox_ui.file.is_none() && s.error.is_none();
    let header=header_bar(s,&mut layer);
    let chat=col().key("sandbox-chat-host").w_full().max_w(980.0).grow(1.0).min_w(0.0).min_h(0.0).gap(10.0).items_center()
        .child(chat_history(s,&mut layer,empty,centered))
        .children(confirmation(s))
        .children(error_panel(s))
        .child(composer(s))
        .children(centered.then(||el().key("sandbox-empty-bottom-space").grow(1.0).min_h(0.0)));
    inspector::overlay(s,&mut layer);
    super::super::sandbox_diagnostics::overlay(s,&mut layer);
    messages::edit_dialog(s,&mut layer);
    messages::image_dialog(s,&mut layer);
    let page=col().key("page-sandbox").w_full().h_full().fill(c(BACKGROUND)).px(24.0).py(16.0).gap(12.0).items_center()
        .child(header)
        .child(chat);
    rune_kit::root(super::super::shell(s,page),layer)
}

fn empty_conversation(s: &State, centered: bool) -> El {
    let selected = s.selection.map(|selection| selection.character);
    let name = inspector::roster_name(s);
    let portrait = if s.group_mode(){inspector::roster_avatars(s,68.0)}else{el().size(82.0,82.0).radius(41.0).fill(c(ACCENT_SOFT)).border(1.0,c(ACCENT_BORDER)).center().children(selected.map(|id|character_avatar(s,id,72.0)))};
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
    s.conversation.as_ref().is_some_and(|snapshot| snapshot.messages.is_empty() && request_progress::visible(snapshot).is_none() && snapshot.group.as_ref().and_then(|g|g.turn.as_ref()).is_none_or(|t|!t.busy()))
}

fn chat_history(s: &State, layer: &mut Vec<El>, empty: bool, centered: bool) -> El {
    if empty {
        return col().key("chat-scroll").w_full().grow(1.0).min_h(0.0).child(empty_conversation(s,centered));
    }
    let mut host = col().key(format!("sandbox-history-{}-{}", s.conversation.as_ref().map_or(uuid::Uuid::nil(),|v|v.selection.branch_id.0), s.conversation.as_ref().map_or(0, |v| v.selection.generation)))
        .w_full().grow(1.0).min_h(0.0).clip_rounded(0.0)
        .child(col().key("chat-scroll").w_full().grow(1.0).min_h(0.0)
            .scroll(ScrollSpec { stick_bottom: true }).scroll_anchor()
            .scroll_fade(ScrollFade::strength(28.0).with_end(ScrollFade::strength(12.0)))
            .scroll_margin(28.0)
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
        list = participants::append(s,snapshot,start,list,layer);
        if s.sandbox_live() && let Some(progress) = request_progress::view(s, snapshot) {
            let mut host = col().key("sandbox-request-growth").w_full();
            if request_progress::streaming_content(snapshot).is_some() {
                host = host.growth(rune::GrowthSpec::default());
            }
            list = list.child(host.child(progress));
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
    if ui.auto_send_ticket().is_some() { return None; }
    let has_status=ui.capture.as_ref().is_some_and(|v|!v.status.is_empty());
    if ui.file.is_none() && !ui.capture_open && !ui.capture_busy() && !ui.has_preview() && !ui.buffering() && !has_status { return None; }
    let idle=ui.media_idle();
    let mut group=col().key("sandbox-media").w_full().gap(6.0);
    if let Some(file) = &ui.file {
        let name = std::path::Path::new(&file.path).file_name().and_then(|v|v.to_str()).unwrap_or(&file.path);
        let mut icon=el().size(34.0,28.0).radius(5.0).clip_rounded(5.0).fill(c(CONTROL)).center();
        if let Some(image)=file.preview.as_ref().filter(|v|v.is_ready()&&v.error().is_none()) {
            icon=icon.pixels_fit(image.pixels(),SurfaceFit::Fit);
        } else {icon=icon.child(sk::glyph('\u{f15b}',13.0,ICON));}
        group = group.child(
            row()
                .key("sandbox-file-staged")
                .items_center()
                .gap(8.0)
                .child(icon)
                .child(
                    label(name, 12.0, 500.0, TEXT)
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                )
                .child(
                    icon_button("sandbox-file-discard",local(s,"Убрать файл","Remove file"),'\u{f00d}',28.0,idle,false)
                        .on_press(|s: &mut State| {
                            if s.sandbox_ui.media_idle() {
                                s.sandbox_ui.file = None;
                            }
                        }),
                ),
        );
    }
    if ui.capture_open || ui.capture_busy() || ui.has_preview() || ui.buffering() || has_status {
        group = group.child(capture_panel(s));
    }
    Some(col().key("sandbox-media-scroll").w_full().max_h(180.0).min_h(0.0)
        .scroll(ScrollSpec::default()).child(group))
}

fn capture_panel(s: &State) -> El {
    let ui = &s.sandbox_ui;
    let mut panel = col().key("sandbox-capture").w_full().gap(6.0);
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
    if view.preview_id.is_none() { panel = panel.child(row().w_full().scroll_x().child(sources)); }
    if view.preview_id.is_none() {
        let selected=s.settings.as_ref().and_then(|v|v.values.capture.camera.device_id.as_deref());
        let index=selected.and_then(|id|view.camera_index(id));
        let mut cameras=row().gap(6.0).items_center();
        if let Some(index)=index {
            let inventory=view.camera_inventory;
            cameras=cameras.child(button(&format!("sandbox-camera-{index}"),view.cameras[index].clone()).h(32.0).disabled(!ready).on_press(move|s:&mut State|s.capture_action(Action::Camera(inventory,index,s.sandbox_ui.count))));
        }else{
            cameras=cameras.child(label(local(s,if selected.is_some(){"Выбранная камера недоступна"}else{"Выберите камеру в настройках"},if selected.is_some(){"Selected camera unavailable"}else{"Select a camera in settings"}),12.0,400.0,MUTED));
        }
        cameras=cameras.child(button("sandbox-capture-settings",local(s,"Настройки","Settings")).h(32.0).on_press(|s:&mut State|{s.select_settings_tab(super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Images));s.navigate(Page::Settings);}));
        panel=panel.child(row().w_full().scroll_x().child(cameras));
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
        let open=ui.capture_preview_open;
        let title=format!("{} · {}",local(s,"Снимки","Images"),ui.images.len());
        let trigger=row().key("sandbox-capture-preview-toggle").grow(1.0).min_w(0.0).h(32.0).gap(8.0).items_center().px(5.0).radius(7.0)
            .role("button").focusable(true).expanded(open).label(&title).hover_fill(c(CONTROL))
            .child(message_media::album_icon(ui.images.len(),Some(&ui.images)))
            .child(label(title,12.0,550.0,TEXT).grow(1.0).truncate())
            .child(sk::glyph(if open{'\u{f077}'}else{'\u{f078}'},10.0,MUTED))
            .on_press(move|s:&mut State|{if s.sandbox_ui.capture.as_ref().and_then(|v|v.preview_id)==Some(id){s.sandbox_ui.capture_preview_open=!s.sandbox_ui.capture_preview_open;}});
        panel=panel.child(row().w_full().gap(4.0).items_center().child(trigger)
            .child(icon_button("sandbox-capture-discard",local(s,"Удалить кадры","Discard frames"),'\u{f00d}',28.0,live&&!ui.message_pending(),false)
                .on_press(|s:&mut State|s.capture_action(Action::Discard))));
        if open {
            let thumbnails=row().gap(6.0).children(ui.images.iter().enumerate().map(|(i,image)|{
                let item=el().key(format!("sandbox-capture-preview-{i}")).size(120.0,78.0).radius(6.0).fill(c(CONTROL)).clip_rounded(6.0);
                if image.error().is_some(){item.center().child(label(local(s,"Ошибка JPEG","JPEG error"),11.0,500.0,DANGER))}
                else{item.pixels_fit(image.pixels(),SurfaceFit::Fit)}
            }));
            panel=panel.child(row().w_full().scroll_x().child(thumbnails));
        }
    }
    let buffer_controls = |source: BufferSource, start: Option<Action>, key: &str, title: String| {
        let active = view.buffers.iter().find(|buffer| buffer.source == source);
        let mut controls = row().w_full().gap(6.0).items_center();
        if let Some(buffer) = active {
            controls = controls.child(label(format!("{title} · {}/{}", buffer.frames, neuromita::video_capture::MAX_CAPTURE_FRAMES), 12.0, 550.0, TEXT).grow(1.0).wrap())
                .child(button(&format!("sandbox-buffer-{key}-stage"), local(s,"Прикрепить кадры","Attach frames")).h(30.0)
                    .disabled(!ready || buffer.frames < usize::from(ui.count))
                    .on_press(move |s: &mut State| s.capture_action(Action::StageBuffer(source,s.sandbox_ui.count))))
                .child(button(&format!("sandbox-buffer-{key}-stop"), local(s,"Стоп","Stop")).h(30.0)
                    .on_press(move |s: &mut State| s.capture_action(Action::StopBuffer(source))));
        } else if let Some(start) = start {
            controls = controls.child(button(&format!("sandbox-buffer-{key}-start"), title).h(30.0).disabled(!ready)
                .on_press(move |s: &mut State| s.capture_action(start.clone())));
        }
        let mut section = col().w_full().gap(4.0).child(controls);
        if let Some(buffer) = active {
            let mut analysis = row().w_full().gap(6.0).items_center();
            if let Some(state) = &buffer.analysis {
                let status = if state.pending { local(s,"Запрос выполняется","Request running") } else { local(s,"Ожидание","Waiting") };
                analysis = analysis.child(label(format!("{} · {} / {} {} · {status}",local(s,"Автоанализ","Periodic analysis"),state.count,state.interval_secs,local(s,"с","s")),11.0,500.0,ACCENT_HOVER).grow(1.0).wrap())
                    .child(button(&format!("sandbox-analysis-{key}-stop"),local(s,"Остановить анализ","Stop analysis")).h(30.0)
                        .on_press(move|s:&mut State|s.capture_action(Action::StopAnalysis(source))));
            } else {
                analysis = analysis.child(button(&format!("sandbox-analysis-{key}-start"),local(s,"Начать автоанализ","Start periodic analysis")).h(30.0)
                    .disabled(!ready || s.chat_roster().is_none_or(|roster|roster.is_group()))
                    .on_press(move|s:&mut State|s.capture_action(Action::StartAnalysis(source,s.sandbox_ui.count,s.sandbox_ui.analysis_interval_secs))));
            }
            section = section.child(analysis);
        }
        section
    };
    if ui.buffering() || (ui.capture_open && view.preview_id.is_none() && !ui.capture_busy()) {
        if ui.buffering() {
            panel = panel.child(label(local(s,"Буфер хранится локально. Автоанализ отдельно отправляет кадры выбранной модели и создаёт сообщения в истории; остановка буфера или выход из Песочницы прекращает новые запросы.","The buffer stays local. Periodic analysis separately sends frames to the selected model and creates chat history; stopping the buffer or leaving Sandbox stops new requests."),11.0,400.0,MUTED).wrap())
                .child(row().w_full().items_center().gap(4.0)
                .child(label(local(s,"Интервал нового анализа","New analysis interval"),11.0,500.0,MUTED).grow(1.0).wrap())
                .children(ANALYSIS_INTERVALS_SECS.into_iter().map(|secs| button(&format!("sandbox-analysis-interval-{secs}"),format!("{secs} {}",local(s,"с","s"))).h(28.0).px(6.0)
                    .fill(c(if ui.analysis_interval_secs==secs { ACCENT_SOFT } else { CONTROL }))
                    .disabled(!ready).on_press(move|s:&mut State|s.sandbox_ui.analysis_interval_secs=secs))));
        }
        let screen_start = Some(Action::StartScreenBuffer);
        panel = panel.child(buffer_controls(BufferSource::Screen, screen_start, "screen", local(s,"Буфер экрана","Screen buffer")));
        let selected = s.settings.as_ref().and_then(|v|v.values.capture.camera.device_id.as_deref());
        let camera_start = selected.and_then(|id| view.camera_index(id)).map(|index| Action::StartCameraBuffer(view.camera_inventory,index));
        panel = panel.child(buffer_controls(BufferSource::Camera, camera_start, "camera", local(s,"Буфер камеры","Camera buffer")));
    }
    if !view.status.is_empty() {
        panel = panel.child(label(&view.status, 12.0, 500.0, DANGER).wrap());
    }
    panel
}
