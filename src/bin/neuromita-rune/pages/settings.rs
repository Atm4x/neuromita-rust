use super::super::strings;
use super::super::{
    components::{button, error_panel, header, language_options},
    state::{Page, State},
    theme::*,
};
use crate::desktop_common::runtime::Command;
use rune::{El, ScrollSpec, col, row};
pub fn view(s: &State) -> El {
    let mut body_view = col().w_full().gap(16.0).child(
        panel()
            .key("language-card")
            .w_full()
            .padding(22.0)
            .gap(12.0)
            .child(heading(s.t(strings::settings_language())))
            .child(body(s.t(strings::settings_language_hint())).wrap())
            .child(language_options(s)),
    );
    if s.pending_language.is_some() {
        body_view = body_view.child(body(s.t(strings::settings_saving())));
    }
    if let Some(settings) = &s.settings {
        let tts = settings.values.speech.tts.enabled;
        let asr = settings.values.speech.asr.enabled;
        let voice = settings.values.voice.in_launcher;
        let state_label = |v: bool| {
            if v {
                s.t(strings::settings_on())
            } else {
                s.t(strings::settings_off())
            }
        };
        body_view = body_view.child(
            panel()
                .key("speech-card")
                .padding(22.0)
                .gap(10.0)
                .child(heading(s.t(strings::settings_speech())))
                .child(
                    row()
                        .items_center()
                        .child(body(s.t(strings::settings_tts())))
                        .child(spacer())
                        .child(
                            button("toggle-tts", state_label(tts)).on_press(|s: &mut State| {
                                if let Some(v) = &s.settings {
                                    let mut p = v.values.speech.tts.clone();
                                    p.enabled = !p.enabled;
                                    s.dispatch(Command::SaveTts(p));
                                }
                            }),
                        ),
                )
                .child(divider())
                .child(
                    row()
                        .items_center()
                        .child(body(s.t(strings::settings_chat_voice())))
                        .child(spacer())
                        .child(button("toggle-chat-voice", state_label(voice)).on_press(
                            move |s: &mut State| {
                                s.dispatch(Command::VoiceInLauncher(!voice));
                            },
                        )),
                )
                .child(divider())
                .child(
                    row()
                        .items_center()
                        .child(body("ASR"))
                        .child(spacer())
                        .child(button("toggle-asr", state_label(asr)).on_press(
                            move |s: &mut State| {
                                s.dispatch(Command::AsrWorkerEnabled(!asr));
                            },
                        )),
                ),
        );
    }
    if let Some(error) = error_panel(s) {
        body_view = body_view.child(error);
    }
    body_view = body_view.child(body(s.t(strings::settings_remaining())).wrap());
    col()
        .key("page-settings")
        .w_full()
        .h_full()
        .padding(PAGE_PAD)
        .gap(20.0)
        .fill(c(BACKGROUND))
        .child(header(s, Page::Settings, s.t(strings::settings_subtitle())))
        .child(
            col()
                .key("settings-scroll")
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body_view),
        )
        .child(
            row()
                .key("settings-footer")
                .h(42.0)
                .items_center()
                .child(body(s.t(strings::settings_auto_save())).wrap()),
        )
}
