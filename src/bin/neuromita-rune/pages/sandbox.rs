use super::super::strings;
use super::super::{
    components::error_message,
    state::{Page, State},
    theme::*,
};
use crate::desktop_common::contracts::{capture::Action, Command};
use neuromita::character::{CharacterId, character_definition};
use rune::{El, ScrollFade, ScrollSpec, SurfaceFit, TextStyle, col, el, row, text_input};
mod inspector;
mod messages;
mod message_media;
mod structured_effects;
mod request_progress;
mod participants;

use super::super::{sandbox_state::{ChangeKind, ChangePhase}, settings_kit as sk};
use neuromita::audio::controller::SpeechSessionPhase;

pub(super) fn icon_button(key: &str, title: String, icon: char, size: f32, enabled: bool, selected: bool) -> rune_kit::headless::Button {
    let visual=el().key(key).help(&title)
        .size(size,size).center().radius(10.0).fill(c(if selected {ACCENT_SOFT}else{TRANSPARENT}))
        .hover_fill(c(SETTINGS_BUTTON_HOVER)).focus_ring(2.0,1.0,c(ACCENT))
        .child(sk::static_glyph(icon, if size >= 40.0 {18.0}else{14.0}, if enabled {ICON}else{SUBTLE}));
    rune_kit::headless::Button::new(visual).label(title).disabled(!enabled)
}

fn action_scope(s:&State)->impl Fn(&State)->bool+Copy+use<> {
    let navigation=s.navigation_epoch();
    let origin=s.origin();
    let selection=s.sandbox_ui.conversation.snapshot().map(|v|v.selection);
    move |s| s.page==Page::Sandbox && s.navigation_epoch()==navigation && s.origin()==origin
        && s.sandbox_ui.conversation.snapshot().map(|v|v.selection)==selection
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

const ATTACH_TRIGGER: &str = "sandbox-toggle-capture";

fn can_attach(s: &State) -> bool { s.can_attach() }

fn attachment_item(id: &str, title: String, icon: char, enabled: bool) -> rune_kit::headless::MenuItem {
    let visual = sk::button_visual(id, title.clone(), Some(icon), false, enabled)
        .w_full().h(32.0).justify_start().fill(c(TRANSPARENT)).border(1.0, c(TRANSPARENT));
    rune_kit::headless::MenuItem::new(id, title).disabled(!enabled).visual(visual)
}

fn attachments(s: &State, layer: &mut Vec<El>) {
    if !s.sandbox_ui.attach_menu_open || !can_attach(s) { return; }
    let close = |s: &mut State| s.sandbox_ui.attach_menu_open = false;
    let available = s.sandbox_ui.capture.as_ref().is_some_and(|view| view.available);
    let permissions = s.settings.as_ref().map(|snapshot| &snapshot.values.capture);
    let screen_allowed = available && permissions.is_some_and(|v| v.screen_allowed);
    let webcam_allowed = available && permissions.is_some_and(|v| v.webcam_allowed);
    let selected = permissions.and_then(|v| v.camera.device_id.as_deref()).map(str::to_owned);
    let title = local(s, "Выберите файл", "Choose file");
    let epoch = s.navigation_epoch();
    let scope = action_scope(s);
    let menu = rune_kit::headless::Menu::new("sandbox-attachment")
        .label(local(s,"Прикрепить","Attach"))
        .container(col().w(216.0).padding(5.0).radius(11.0).fill(c(PANEL)).border(1.0,c(BORDER))
            .shadow(4.0,18.0,c("#00000066")))
        .item(attachment_item("file",local(s,"Файл","File"),'\u{f15b}',true))
        .item(attachment_item("screen",local(s,"Снимок экрана","Screenshot"),'\u{f108}',screen_allowed))
        .item(attachment_item("camera",
            if selected.is_some() { local(s,"Кадр с веб-камеры","Webcam snapshot") } else { local(s,"Выбрать веб-камеру…","Choose webcam…") },
            '\u{f030}',webcam_allowed))
        .on_choose_tx(move |s: &mut State, _, id, tx| {
            if !scope(s) || !can_attach(s) || !s.sandbox_ui.attach_menu_open { tx.live_only(); return; }
            match id {
                "file" => s.choose_sandbox_file(epoch, title.clone(), tx),
                "screen" if screen_allowed => s.capture_action(Action::Screen(1)),
                "camera" if webcam_allowed && s.sandbox_ui.capture.as_ref().is_some_and(|v| v.available)
                    && s.settings.as_ref().is_some_and(|v| v.values.capture.webcam_allowed && v.values.capture.camera.device_id == selected) => {
                    if selected.is_some() { s.capture_action(Action::SelectedCamera); }
                    else {
                        close(s);
                        s.navigate(Page::Settings);
                        s.select_settings_tab(super::super::settings_state::Tab::Section(neuromita::settings::SettingsArea::Images));
                    }
                }
                _ => tx.live_only(),
            }
        }).build()
        .focus_return(ATTACH_TRIGGER).modal(true,close)
        .anchored_fit(ATTACH_TRIGGER,rune::Side::Top,rune::Align::Start,6.0);
    layer.push(menu);
}

fn speech_strip(s: &State, border: &str) -> Option<El> {
    let frame = col().key("sandbox-asr-strip").w_full().gap(2.0).px(10.0).py(7.0)
        .radius(11.0).fill(c(PANEL)).border(1.0, c(border));
    if let Some(review) = &s.asr_ui.review {
        let scope = s.speech_review_scope();
        let input = text_input(&review.text, TextStyle::new(13.0, 450.0))
            .key(format!("sandbox-asr-review-{}", review.revision))
            .label(local(s,"Распознанный текст","Recognized text"))
            .w_full().min_w(0.0).min_h(27.0).color(c(TEXT)).wrap_anywhere()
            .disabled(review.pending).on_edit_opt(move |s: &mut State| {
                if scope.is_none() || s.speech_review_scope() != scope { return None; }
                s.asr_ui.review.as_mut().map(|r| &mut r.text)
            })
            .on_input_key(move |s: &mut State, ev, tx| {
                if ev.mods.shift || ev.mods.ctrl || ev.mods.cmd || ev.mods.alt { return false; }
                match ev.key {
                    rune::Key::Enter => { if !tx.key_repeat() { s.resolve_speech_review(scope,true); } true }
                    rune::Key::Escape => { if !tx.key_repeat() { s.resolve_speech_review(scope,false); } true }
                    _ => false,
                }
            });
        let confirm = s.can_confirm_speech_review();
        return Some(frame.child(row().w_full().items_center().gap(8.0)
            .child(col().grow(1.0).min_w(0.0).gap(1.0)
                .child(label(local(s,"Распознанный текст","Recognized text"),10.0,600.0,MUTED))
                .child(rune::auto_grow(input,1,3).max_h(64.0).min_h(27.0)))
            .child(icon_button("sandbox-asr-confirm",local(s,"Добавить в поле ввода","Add to message input"),'\u{f00c}',32.0,confirm,confirm)
                .on_press(move |s: &mut State| s.resolve_speech_review(scope,true)).build())));
    }
    if !s.settings.as_ref()?.values.speech.asr.confirm_streamed_text { return None; }
    let partial = s.live_speech_partial()?;
    Some(frame.key("sandbox-asr-partial")
        .child(row().gap(6.0).items_center().child(sk::glyph('\u{f130}',11.0,ACCENT))
            .child(label(local(s,"Распознавание · предварительный текст","Recognizing · partial transcript"),10.0,600.0,ACCENT)))
        .child(label(partial,13.0,450.0,MUTED).wrap().max_h(64.0).clip_rounded(0.0)
            .key("sandbox-asr-partial-text").live_text_reflow(&s.asr_ui.partial_text)))
}

fn composer(s: &State) -> El {
    let scope=action_scope(s);
    let live=s.sandbox_live();
    let mic=&s.asr_ui.session.phase;
    let mic_active=*mic==SpeechSessionPhase::Listening;
    let mic_enabled=live && !matches!(mic,SpeechSessionPhase::Starting|SpeechSessionPhase::Stopping)
        && (mic_active || s.settings.as_ref().is_some_and(|v|v.values.speech.asr.enabled));
    let preview = s.inline_speech_partial().zip(s.settings.as_ref()).map(|(partial, settings)| {
        rune::TextEdit::new(neuromita::presentation::SpeechChatPresenter::compose_transcript(
            &s.sandbox_ui.composer.editor.text, partial, settings.values.speech.asr.merge_chat,
        ))
    });
    let input=text_input(preview.as_ref().unwrap_or(&s.sandbox_ui.composer.editor),TextStyle::new(14.0,450.0))
        .key("chat-input").label(local(s,"Сообщение","Message")).w_full().min_w(0.0).min_h(36.0).padding(5.0).color(c(TEXT))
        .placeholder(local(s,"Напиши что-нибудь Мите…","Write something to Mita…"),c(MUTED))
        .disabled(!live || s.sandbox_ui.message_pending());
    let input = if preview.is_some() {
        input.read_only(true).label(local(s,"Распознавание речи","Recognizing speech"))
    } else {
        input
            .on_edit(|s: &mut State| &mut s.sandbox_ui.composer.editor)
            .on_input_change(|s: &mut State, _| s.draft_changed())
            .on_input_key(|s: &mut State, ev, tx| {
                if ev.key == rune::Key::Enter && !ev.mods.shift && !ev.mods.ctrl && !ev.mods.cmd && !ev.mods.alt {
                    if !tx.key_repeat() {
                        request_progress::submit(s);
                    }
                    true
                } else {
                    false
                }
            })
    };
    let controls = row().w_full().min_h(36.0).items_center().gap(4.0)
        .child(icon_button(ATTACH_TRIGGER,local(s,"Прикрепить","Attach"),'\u{f0c6}',32.0,can_attach(s),s.sandbox_ui.attach_menu_open)
            .expanded(s.sandbox_ui.attach_menu_open).has_popup(rune::HasPopup::Menu).controls("sandbox-attachment-menu")
            .on_press(move |s: &mut State| {
                if scope(s) && can_attach(s) {
                    s.sandbox_ui.inspector_open = false;
                    s.sandbox_ui.attach_menu_open = !s.sandbox_ui.attach_menu_open;
                }
            }).build())
        .child(icon_button("sandbox-microphone",local(s,if mic_active{"Остановить голосовой ввод"}else{"Начать голосовой ввод"},if mic_active{"Stop voice input"}else{"Start voice input"}),'\u{f130}',32.0,mic_enabled,mic_active)
            .on_press(move |s: &mut State| {
                if scope(s) && s.sandbox_live() && let Some(origin)=s.origin() {
                    let phase=&s.asr_ui.session.phase;
                    if *phase==SpeechSessionPhase::Listening {s.dispatch(Command::ChatSpeechToggle(origin,false));}
                    else if matches!(phase,SpeechSessionPhase::Stopped|SpeechSessionPhase::Failed) && s.settings.as_ref().is_some_and(|v|v.values.speech.asr.enabled) {s.dispatch(Command::ChatSpeechToggle(origin,true));}
                }
            }).build())
        .children(s.sandbox_ui.composer.rejected().then(|| icon_button("sandbox-draft-retry",local(s,"Повторить синхронизацию черновика","Retry draft sync"),'\u{f021}',32.0,live,false)
            .on_press(move |s: &mut State|if scope(s) && s.sandbox_ui.composer.rejected(){s.draft_changed()}).build()))
        .child(spacer())
        .child(label("Shift + Enter",10.0,450.0,SUBTLE).truncate())
        .child(request_progress::send_button(s));
    let border = if mic_active || s.asr_ui.review.is_some() { ACCENT_BORDER } else { BORDER };
    let input_box=col().key("chat-composer").w_full().gap(3.0).padding(8.0).radius(11.0)
        .fill(c(PANEL)).border(1.0,c(border))
        .child(rune::auto_grow(input,1,4).max_h(80.0).min_h(36.0))
        .child(controls);

    // The staged attachment raises the outer composer outline (6899d134).
    // Only the explicit preview uses this tray; the source menu stays floating.
    let composer = if let Some(media) = media_controls(s) {
        col().key("sandbox-attachment-tray").w_full().gap(0.0).radius(12.0)
            .fill(c(SIDEBAR)).border(1.0, c(border))
            .child(col().w_full().px(9.0).pt(7.0).pb(4.0).child(media))
            .child(input_box)
    } else {
        input_box
    };
    col().key("sandbox-composer-stack").w_full().max_w(780.0).min_w(0.0).gap(6.0)
        .children(speech_strip(s, border)).child(composer)
}

fn confirmation(s: &State) -> Option<El> {
    let flow=s.sandbox_ui.change?;
    let title=match flow.kind {ChangeKind::Clear=>local(s,"Очистить чат?","Clear chat?"),ChangeKind::Reset=>local(s,"Сбросить контекст персонажа?","Reset character context?"),ChangeKind::Hide(_)=>local(s,"Удалить сообщение?","Delete message?"),ChangeKind::Revise(_)=>local(s,"Сохранить изменения сообщения?","Save message changes?")};
    let detail=match flow.phase {
        ChangePhase::Preview=>local(s,"Подготовка операции…","Preparing operation…"),
        ChangePhase::Confirm(count)=>format!("{}: {count}",local(s,"Сообщений в предварительном просмотре","Messages in preview")),
        ChangePhase::Finishing{..}=>local(s,"Ожидание результата…","Waiting for the result…"),
    };
    Some(panel().key("sandbox-confirmation").w_full().padding(10.0).gap(6.0).border(1.0,c(DANGER))
        .child(label(title,13.0,700.0,TEXT)).child(sk::hint(detail))
        .children(matches!(flow.kind,ChangeKind::Hide(_)).then(||sk::hint(if s.group_mode(){local(s,"Сообщение скрывается для участников текущего диалога. Исходное событие сохраняется.","The message is hidden for current participants. The original event is retained.")}else{local(s,"Сообщение скрывается только для выбранного персонажа. Исходное событие сохраняется.","The message is hidden only for the selected character. The original event is retained.")})))
        .child(row().gap(8.0).child(spacer())
            .child(sk::button_enabled("sandbox-change-abort",local(s,"Отмена","Cancel"),None,false,!matches!(flow.phase,ChangePhase::Finishing{..}), |visual| visual.h(32.0)).on_press(move |s: &mut State|if s.sandbox_ui.change == Some(flow) { s.sandbox_decide_change(false); }).build())
            .child(sk::button_enabled("sandbox-change-confirm",local(s,"Подтвердить","Confirm"),None,true,matches!(flow.phase,ChangePhase::Confirm(_)), |visual| visual.h(32.0)).on_press(move |s: &mut State|if s.sandbox_ui.change == Some(flow) { s.sandbox_decide_change(true); }).build())))
}

pub fn view(s: &State) -> El {
    let mut layer=Vec::new();
    let empty = is_empty_conversation(s);
    let centered = empty && s.sandbox_ui.media_idle() && s.sandbox_ui.file.is_none();
    let header=header_bar(s,&mut layer);
    let chat=col().key("sandbox-chat-host").w_full().max_w(980.0).grow(1.0).min_w(0.0).min_h(0.0).gap(10.0).items_center()
        .child(chat_history(s,empty,centered))
        .children(confirmation(s))
        .child(sk::operation_feedback("sandbox-operation-feedback", error_message(s).map(|error| (error.to_owned(), DANGER))))
        .child(composer(s))
        .children(centered.then(||el().key("sandbox-empty-bottom-space").grow(1.0).min_h(0.0)));
    attachments(s,&mut layer);
    inspector::overlay(s,&mut layer);
    super::super::sandbox_diagnostics::overlay(s,&mut layer);
    messages::menu_overlay(s,&mut layer);
    messages::edit_dialog(s,&mut layer);
    messages::image_dialog(s,&mut layer);
    let page=col().key("page-sandbox").w_full().h_full().fill(c(BACKGROUND)).px(24.0).py(16.0).gap(12.0).items_center()
        .on_layout_tx(|s: &mut State, _, tx| {
            if s.page == Page::Sandbox && s.sandbox_ui.set_media_scale(tx.scale()) { s.queue_thumbnail(); }
            else { tx.live_only(); }
        })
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
    s.sandbox_ui.conversation.snapshot().is_some_and(|snapshot| snapshot.messages.is_empty() && s.sandbox_ui.conversation.request_visual().is_none() && snapshot.group.as_ref().and_then(|g|g.turn.as_ref()).is_none_or(|t|!t.busy()))
}

fn chat_history(s: &State, empty: bool, centered: bool) -> El {
    if empty {
        return col().key("chat-scroll").w_full().grow(1.0).min_h(0.0).child(empty_conversation(s,centered));
    }
    let mut host = col().key(format!("sandbox-history-{}-{}", s.sandbox_ui.conversation.snapshot().map_or(uuid::Uuid::nil(),|v|v.selection.branch_id.0), s.sandbox_ui.conversation.snapshot().map_or(0, |v| v.selection.generation)))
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
            .child(messages(s)));
    if !s.sandbox_ui.chat_at_bottom {
        let scope=action_scope(s);
        host = host.child(icon_button("sandbox-jump-latest", local(s,"К последнему сообщению","Jump to latest"), '\u{f107}', 36.0, true, false)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| if scope(s) {tx.scroll_to_bottom("chat-scroll")} else {tx.live_only()}).build()
            .pin(None,None,Some(12.0),Some(12.0)).fill(c(CONTROL)).border(1.0,c(BORDER)));
    }
    host
}

fn show_system(s:&State)->bool {
    s.settings.as_ref().is_none_or(|v|v.values.interface.chat_presentation.show_system_messages)
}

fn history_row(s:&State,show:bool,index:usize)->El {
    use super::super::sandbox_projection::HistoryRowKind;
    let row=s.sandbox_ui.conversation.history().row(show,index);
    let snapshot=s.sandbox_ui.conversation.snapshot().expect("virtual history requires an accepted snapshot");
    let message=&snapshot.messages[row.message];
    debug_assert_eq!(row.event,message.event_id);
    match row.kind {
        HistoryRowKind::Message=>messages::lazy_view(s,snapshot,message),
        HistoryRowKind::Participants=>{
            let set=&snapshot.participants[&row.event];
            let active=s.sandbox_ui.conversation.history().last_marker==Some(row.event) && s.chat_roster().is_some_and(|roster|
                roster.audience(neuromita::timeline::conversation::ConversationSpeaker::Player).participants==*set);
            participants::marker(s,row.key.to_owned(),set,active)
        }
    }
}

fn messages(s: &State) -> El {
    let mut list=col().key("chat-messages").gap(10.0).w_full().py(12.0).px(2.0);
    if let Some(snapshot)=s.sandbox_ui.conversation.snapshot() {
        let show=show_system(s);
        let history=s.sandbox_ui.conversation.history();
        let count=history.len(show);
        if count>0 {
            list=list.child(col().key("chat-message-rows").w_full().gap(10.0).growth(rune::GrowthSpec::default())
                .virtual_rows(count,72.0,
                    move |s:&State,i|s.sandbox_ui.conversation.history().row(show,i).key.into(),
                    move |s:&State,i|history_row(s,show,i))
                .virtual_rows_version(history.version(show)).virtual_rows_append_only());
        }
        if s.sandbox_live() && let Some(progress)=request_progress::view(s,snapshot) {
            let mut host=col().key("sandbox-request-growth").w_full();
            if s.sandbox_ui.conversation.streaming_content().is_some() {
                host=host.growth(rune::GrowthSpec::default());
            }
            list=list.child(host.child(progress));
        }
    } else {
        list=list.child(body(s.t(strings::chat_wait())));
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
    let has_status=ui.capture.as_ref().is_some_and(|v|!v.status.is_empty());
    if ui.file.is_none() && !ui.capture_busy() && !ui.has_preview() && !has_status { return None; }
    let idle=ui.media_idle();
    let mut group=col().key("sandbox-media").w_full().gap(6.0);
    if let Some(file) = &ui.file {
        let scope=action_scope(s);
        let path=file.path.clone();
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
                        .on_press(move |s: &mut State| {
                            if scope(s) && s.sandbox_ui.media_idle() && s.sandbox_ui.file.as_ref().is_some_and(|f|f.path==path) {
                                s.sandbox_ui.file = None;
                            }
                        }).build(),
                ),
        );
    }
    if ui.file.is_none() && (ui.capture_busy() || ui.has_preview() || has_status) {
        group = group.child(capture_panel(s));
    }
    Some(col().key("sandbox-media-scroll").w_full().max_h(180.0).min_h(0.0)
        .scroll(ScrollSpec::default()).child(group))
}

fn capture_panel(s: &State) -> El {
    let ui = &s.sandbox_ui;
    let mut panel = col().key("sandbox-capture").w_full().gap(6.0);
    let live = s.sandbox_live();
    let scope=action_scope(s);
    if ui.capture_busy() {
        panel = panel.child(
            row().key("sandbox-capture-busy")
                .items_center()
                .gap(8.0)
                .child(body(local(
                    s,
                    "Захват выполняется…",
                    "Capture in progress…",
                )))
                .child(spacer())
                .child(
                    icon_button("sandbox-capture-cancel",local(s,"Отменить снимок","Cancel snapshot"),'\u{f00d}',28.0,live&&!ui.message_pending(),false)
                        .on_press(move |s: &mut State| if scope(s) && s.sandbox_ui.capture_busy(){s.capture_action(Action::Discard)}).build(),
                ),
        );
    }
    if let Some(id) = ui.capture.as_ref().and_then(|view| view.preview_id) {
        let open=ui.capture_preview_open;
        let title=local(s,"Снимок","Snapshot");
        let origin=s.origin();
        let navigation=s.navigation_epoch();
        let trigger=rune_kit::headless::Button::new(row().key("sandbox-capture-preview-toggle").grow(1.0).min_w(0.0).h(32.0).gap(8.0).items_center().px(5.0).radius(7.0)
            .hover_fill(c(CONTROL))
            .child(message_media::album_icon(ui.images.len(),Some(&ui.images)))
            .child(label(&title,12.0,550.0,TEXT).grow(1.0).truncate())
            .child(sk::glyph(if open{'\u{f077}'}else{'\u{f078}'},10.0,MUTED)))
            .label(title).expanded(open)
            .on_press(move|s:&mut State|{if s.page==Page::Sandbox && s.navigation_epoch()==navigation && s.origin()==origin && s.sandbox_ui.capture.as_ref().and_then(|v|v.preview_id)==Some(id){s.sandbox_ui.capture_preview_open=!s.sandbox_ui.capture_preview_open;}}).build();
        panel=panel.child(row().key("sandbox-capture-preview-header").w_full().gap(4.0).items_center().child(trigger)
            .child(icon_button("sandbox-capture-discard",local(s,"Убрать снимок","Discard snapshot"),'\u{f00d}',28.0,live&&!ui.message_pending(),false)
                .on_press(move |s:&mut State|if scope(s) && s.sandbox_ui.capture.as_ref().and_then(|v|v.preview_id)==Some(id){s.capture_action(Action::Discard)}).build()));
        if open {
            let thumbnails=row().gap(6.0).children(ui.images.iter().enumerate().map(|(i,image)|{
                let item=el().key(format!("sandbox-capture-preview-{i}")).size(120.0,78.0).radius(6.0).fill(c(CONTROL)).clip_rounded(6.0);
                if image.error().is_some(){item.center().child(label(local(s,"Ошибка JPEG","JPEG error"),11.0,500.0,DANGER))}
                else{item.pixels_fit(image.pixels(),SurfaceFit::Fit)}
            }));
            panel=panel.child(row().key("sandbox-capture-preview-scroll").w_full().scroll_x().child(thumbnails));
        }
    }
    if let Some(status) = ui.capture.as_ref().map(|view| view.status.as_str()).filter(|status| !status.is_empty()) {
        panel = panel.child(label(status, 12.0, 500.0, DANGER).wrap().key("sandbox-capture-status"));
        if ui.media_idle() && !s.sandbox_ui.composer.editor.text.trim().is_empty() {
            panel = panel.child(label(local(s, "Можно отправить текст без снимка.", "You can send the text without a snapshot."), 11.0, 400.0, MUTED).key("sandbox-capture-text-hint"));
        }
    }
    panel
}
