use super::{App, Job, Query, Studio, notice};
use crate::view::VoiceSettings;
use neuromita::panel::{
    model::label,
    speech::{Action, Engine, Setting, View},
};
use slint::{ModelRc, VecModel};

pub(super) fn play(ui: &Studio, wave: String) {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let Ok(wav) = STANDARD.decode(wave) else {
        return;
    };
    if !wav.starts_with(b"RIFF") || wav.get(8..12) != Some(b"WAVE") {
        return;
    }
    #[cfg(windows)]
    {
        #[link(name = "winmm")]
        unsafe extern "system" {
            fn PlaySoundW(sound: *const u8, module: *mut std::ffi::c_void, flags: u32) -> i32;
        }
        use slint::ComponentHandle;
        let weak = ui.as_weak();
        std::thread::spawn(move || {
            // SND_MEMORY | SND_NODEFAULT. Synchronous playback keeps the buffer
            // alive until WinMM is done, without blocking Slint's event loop.
            if unsafe { PlaySoundW(wav.as_ptr(), std::ptr::null_mut(), 4 | 2) } == 0 {
                let _ = weak.upgrade_in_event_loop(|ui| notice(&ui, "请检查系统播放设备。", true));
            }
        });
    }
    #[cfg(not(windows))]
    notice(ui, "此面板仅支持 Windows 语音播放。", true);
}
impl App {
    pub(super) fn show_speech(&mut self, ui: &Studio, view: View) {
        let opt = &view.options;
        let actor = self.actor();
        let speaker = opt.binding(actor);
        let bound = view.speakers.contains(&speaker);
        ui.set_voice_options(VoiceSettings {
            engines: ModelRc::new(VecModel::from(
                Engine::ALL.map(|e| e.label().into()).to_vec(),
            )),
            selected: Engine::ALL
                .iter()
                .position(|e| *e == opt.engine)
                .unwrap_or_default() as i32,
            detail: view.detail.as_str().into(),
            game: opt.game,
            chat: opt.chat,
            volume: opt.volume.into(),
            speed: opt.speed.into(),
            timeout: opt.timeout.into(),
            actor: label(actor).into(),
            speaker: if opt.engine == Engine::System {
                "系统中文"
            } else if bound {
                label(speaker)
            } else {
                "未绑定"
            }
            .into(),
            bindable: !view.speakers.is_empty(),
            ready: opt.engine == Engine::System || bound,
        });
        ui.set_voice_state(
            if view.state.is_empty() {
                "设置自动保存。切换引擎会关闭两项朗读开关。"
            } else {
                &view.state
            }
            .into(),
        );
        ui.set_tts(opt.game || opt.chat);
        self.voice = Some(view);
    }
    pub(super) fn speech(&mut self, ui: &Studio, code: &str, v: i32) {
        if !ui.get_online() || ui.get_busy() {
            return;
        }
        let who = self.actor();
        let action = if code == "open" || self.voice.is_none() {
            Action::Open
        } else if code == "unload" {
            Action::Unload
        } else {
            let Some(view) = &self.voice else { return };
            let opt = &view.options;
            let revision = opt.revision;
            if code == "preview" {
                ui.set_voice_state("正在生成语音，请稍候…".into());
                Action::Preview {
                    revision,
                    who,
                    text: ui.get_voice_text().to_string(),
                }
            } else {
                let adjust =
                    |n: u16, lo: i32, hi: i32| (i32::from(n) + v.signum() * 5).clamp(lo, hi) as u16;
                let setting = match code {
                    "engine" => {
                        let Some(&engine) = Engine::ALL.get(v as usize) else {
                            return;
                        };
                        Setting::Engine { engine }
                    }
                    "game" => Setting::Game { on: !opt.game },
                    "chat" => Setting::Chat { on: !opt.chat },
                    "volume" => Setting::Volume {
                        value: adjust(opt.volume.into(), 0, 100) as u8,
                    },
                    "speed" => Setting::Speed {
                        value: adjust(opt.speed, 50, 200),
                    },
                    "timeout" => Setting::Timeout {
                        value: adjust(opt.timeout, 5, 45),
                    },
                    "bind" if !view.speakers.is_empty() => {
                        let n = view.speakers.len() as i32;
                        let i = view
                            .speakers
                            .iter()
                            .position(|s| *s == opt.binding(who))
                            .map_or(if v < 0 { n - 1 } else { 0 }, |i| {
                                (i as i32 + v.signum()).rem_euclid(n)
                            });
                        Setting::Bind {
                            actor: who,
                            speaker: view.speakers[i as usize],
                        }
                    }
                    _ => return,
                };
                Action::Change { revision, setting }
            }
        };
        ui.set_busy(true);
        self.dispatch(Job::Speech, Query::Speech { action });
    }
}
