//! Model parameters are a compact projection of the native catalog. All mutations retain Core admission.
use super::{
    ACCENT_SOFT, Align, BORDER, CONTROL, DANGER, El, FileDialogOptions, MUTED, PANEL,
    SETTINGS_BUTTON_HOVER, SETTINGS_FIELD, SETTINGS_FIELD_BORDER, SUBTLE, SUCCESS, ScrollSpec,
    Side, State, TEXT, TRANSPARENT, body, button, c, col, divider, el, field, label, language_name,
    mb, primary, primary_enabled, row, tr,
};
use crate::desktop::{
    hub_state::{Confirm, DetailMenu, DetailTab, Model, Package, Pending, Receipt},
    settings_kit as sk,
};
use crate::desktop_common::runtime::{Command, WorkerBrowserCommand};
use neuromita::{
    ai_runtime::AiService,
    character::{CharacterId, character_definition},
    settings::{InferenceParameter, SpeechModelReference, silero_speakers},
};

struct OptionRow {
    id: String,
    title: String,
    detail: String,
    enabled: bool,
}
impl OptionRow {
    fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            detail: String::new(),
            enabled: true,
        }
    }
}
fn selector(
    s: &State,
    menu: DetailMenu,
    key: &'static str,
    title: String,
    current: Option<&str>,
    options: Vec<OptionRow>,
    width: f32,
    layer: &mut Vec<El>,
    choose: impl Fn(&mut State, &str) + Clone + 'static,
) -> El {
    let enabled = !s.hub.locked() && options.iter().any(|o| o.enabled);
    let open = s.hub.detail_menu == Some(menu) && enabled;
    let value = options
        .iter()
        .find(|o| Some(o.id.as_str()) == current)
        .map(|o| o.title.as_str())
        .unwrap_or("—");
    let trigger = row()
        .key(key)
        .role("button")
        .label(&title)
        .expanded(open)
        .focusable(enabled)
        .disabled(!enabled)
        .w(width)
        .min_w(0.0)
        .h(34.0)
        .radius(8.0)
        .px(10.0)
        .gap(8.0)
        .items_center()
        .fill(c(SETTINGS_FIELD))
        .border(1.0, c(SETTINGS_FIELD_BORDER))
        .hover_fill(c(SETTINGS_BUTTON_HOVER))
        .child(
            label(value, 13.0, 550.0, TEXT)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(sk::glyph('\u{f078}', 10.0, MUTED))
        .on_press(move |s: &mut State| {
            if !s.hub.locked() {
                s.hub.detail_menu = if s.hub.detail_menu == Some(menu) {
                    None
                } else {
                    Some(menu)
                };
            }
        });
    if open {
        let list = col()
            .w_full()
            .gap(2.0)
            .children(options.into_iter().map(|o| {
                let checked = current == Some(o.id.as_str());
                let choose = choose.clone();
                let id = o.id.clone();
                row()
                    .key(format!("{key}-option-{id}"))
                    .role("option")
                    .label(&o.title)
                    .checked(checked)
                    .focusable(o.enabled)
                    .disabled(!o.enabled)
                    .w_full()
                    .min_h(34.0)
                    .px(8.0)
                    .gap(8.0)
                    .items_center()
                    .radius(6.0)
                    .fill(c(if checked { ACCENT_SOFT } else { TRANSPARENT }))
                    .hover_fill(c(SETTINGS_BUTTON_HOVER))
                    .child(
                        label(
                            o.title,
                            12.0,
                            if checked { 650.0 } else { 500.0 },
                            if o.enabled { TEXT } else { SUBTLE },
                        )
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap(),
                    )
                    .children(
                        (!o.detail.is_empty()).then(|| label(o.detail, 11.0, 400.0, MUTED).wrap()),
                    )
                    .child(
                        el().w(14.0)
                            .h(16.0)
                            .center()
                            .children(checked.then(|| sk::glyph('\u{f00c}', 11.0, TEXT))),
                    )
                    .on_press(move |s: &mut State| {
                        if !s.hub.locked() {
                            s.hub.detail_menu = None;
                            choose(s, &id);
                        }
                    })
            }));
        layer.push(
            col()
                .key(format!("{key}-menu"))
                .role("listbox")
                .label(&title)
                .w(width.max(220.0))
                .max_h(280.0)
                .padding(5.0)
                .radius(10.0)
                .fill(c(PANEL))
                .border(1.0, c(BORDER))
                .shadow(5.0, 20.0, c("#00000066"))
                .child(
                    col()
                        .w_full()
                        .shrink()
                        .min_h(0.0)
                        .scroll(ScrollSpec::default())
                        .child(list),
                )
                .focus_return(key)
                .modal(true, |s: &mut State| s.hub.detail_menu = None)
                .anchored_fit(key, Side::Bottom, Align::Center, 5.0),
        );
    }
    trigger
}
fn group(key: &str, title: String) -> El {
    col()
        .key(key)
        .w_full()
        .gap(9.0)
        .child(label(title, 15.0, 650.0, TEXT))
}
fn line(title: String, hint: Option<String>, control: El) -> El {
    row()
        .w_full()
        .min_h(34.0)
        .gap(12.0)
        .items_center()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(label(title, 13.0, 500.0, TEXT).wrap())
                .children(hint.map(|h| label(h, 11.0, 400.0, MUTED).wrap())),
        )
        .child(control)
}
fn status(
    s: &State,
    ready: bool,
    yes: neuromita::localization::LocalizedText,
    no: neuromita::localization::LocalizedText,
) -> El {
    row()
        .items_center()
        .gap(6.0)
        .child(
            el().size(6.0, 6.0)
                .radius(3.0)
                .fill(c(if ready { SUCCESS } else { SUBTLE })),
        )
        .child(label(s.t(if ready { yes } else { no }), 12.0, 500.0, MUTED).wrap())
}
fn model_selector(s: &State, p: &Package, m: &Model, layer: &mut Vec<El>) -> El {
    let options = p
        .models
        .iter()
        .map(|model| {
            let mut option = OptionRow::new(&model.id, &model.title);
            option.detail = s.t(if model.readiness.weights_ready {
                tr::hub_installed()
            } else {
                tr::hub_weights_missing()
            });
            option
        })
        .collect();
    let select = selector(
        s,
        DetailMenu::Model,
        "hub-model",
        s.t(tr::hub_model()),
        Some(&m.id),
        options,
        320.0,
        layer,
        |s, id| s.hub.select_model(id.into()),
    );
    row()
        .key("hub-model-section")
        .w_full()
        .items_center()
        .gap(12.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(label(s.t(tr::hub_model()), 13.0, 600.0, TEXT))
                .child(
                    row()
                        .items_center()
                        .gap(10.0)
                        .child(status(
                            s,
                            m.readiness.weights_ready,
                            tr::hub_weights(),
                            tr::hub_weights_missing(),
                        ))
                        .children(
                            (!m.language.is_empty())
                                .then(|| label(language_name(&m.language), 11.0, 500.0, MUTED)),
                        ),
                ),
        )
        .child(select)
}
fn receipt(s: &State, r: &Receipt) -> El {
    let name = match r.service {
        AiService::Tts => "TTS",
        AiService::Asr => "ASR",
        AiService::Embedding => "Embedding",
        AiService::Reranker => "Reranker",
        AiService::VoiceConversion => "RVC",
        _ => "Worker",
    };
    let current = r.clone();
    let reload = matches!(r.service, AiService::Embedding | AiService::Reranker);
    let action = if r.selected && !reload {
        row()
            .items_center()
            .gap(6.0)
            .child(sk::glyph('\u{f00c}', 12.0, SUCCESS))
            .child(label(s.t(tr::hub_selected()), 12.0, 500.0, TEXT))
    } else {
        primary_enabled(
            &format!("hub-select-{name}-{}", r.reference.revision),
            s.t(if r.selected {
                tr::hub_reload()
            } else {
                tr::hub_select()
            }),
            r.selectable && !s.hub.locked(),
        )
        .h(34.0)
        .on_press(move |s: &mut State| s.hub_select(current.clone()))
    };
    let mut result = col().w_full().gap(8.0).child(line(
        name.into(),
        Some(s.t(if r.ready {
            tr::hub_ready()
        } else if r.selected {
            tr::hub_selected()
        } else {
            tr::hub_weights()
        })),
        action,
    ));
    if r.rvc_required {
        result = result.child(
            label(
                s.t(if r.rvc_available {
                    tr::hub_rvc_required()
                } else {
                    tr::hub_rvc_missing()
                }),
                12.0,
                500.0,
                if r.rvc_available { MUTED } else { DANGER },
            )
            .wrap(),
        );
    } else if r.rvc_available || r.rvc_enabled {
        let reference = SpeechModelReference::rust(&r.reference.model_id, &r.reference.revision);
        let enabled = r.rvc_enabled;
        let title = s.t(tr::hub_rvc_conversion());
        result = result.child(line(
            title.clone(),
            None,
            sk::switch_control(
                "hub-rvc-toggle",
                title,
                enabled,
                !s.hub.locked(),
                move |s| {
                    s.hub_submit(
                        Pending::VoiceConversion,
                        Command::SetVoiceConversion(reference.clone(), !enabled),
                    )
                },
            ),
        ));
    }
    result
}
fn execution(s: &State, p: &Package, layer: &mut Vec<El>) -> El {
    let options = p
        .backends
        .iter()
        .map(|b| {
            let mut o = OptionRow::new(b.id.as_str(), b.title());
            o.enabled = b.available;
            if !b.available {
                o.detail = s.t(tr::hub_not_ready());
            }
            o
        })
        .collect();
    let select = selector(
        s,
        DetailMenu::Backend,
        "hub-backend",
        s.t(tr::hub_backend()),
        s.hub.backend.map(|b| b.as_str()),
        options,
        220.0,
        layer,
        |s, id| {
            let backend = s
                .hub
                .package()
                .and_then(|p| p.backends.iter().find(|b| b.id.as_str() == id))
                .map(|b| b.id);
            if let Some(backend) = backend {
                s.hub.choose_backend(backend);
            }
        },
    );
    let mut result = group("hub-execution", s.t(tr::hub_execution())).child(line(
        s.t(tr::hub_backend()),
        None,
        select,
    ));
    if let Some(b) = s.hub.backend() {
        if b.gpu {
            let mut options = vec![OptionRow::new("", s.t(tr::hub_automatic()))];
            options.extend(b.adapters.iter().map(|(id, name)| OptionRow::new(id, name)));
            let gpu = selector(
                s,
                DetailMenu::Gpu,
                "hub-gpu",
                s.t(tr::hub_gpu()),
                Some(s.hub.gpu.as_deref().unwrap_or("")),
                options,
                320.0,
                layer,
                |s, id| {
                    s.hub.gpu = (!id.is_empty()).then(|| id.to_owned());
                },
            );
            result = result.child(line(s.t(tr::hub_gpu()), None, gpu).key("hub-gpu-section"));
        }
        if let Some(dep) = b.missing {
            result = result.child(line(
                s.t(tr::hub_runtime_missing()),
                None,
                primary("hub-runtime-install", s.t(tr::hub_install()))
                    .h(34.0)
                    .disabled(s.hub.locked())
                    .on_press(move |s: &mut State| {
                        if !s.hub.locked() {
                            s.hub.confirmation = Some(Confirm::Runtime(dep));
                        }
                    }),
            ));
        }
        for error in &b.errors {
            result = result.child(label(error, 12.0, 400.0, DANGER).wrap());
        }
    } else {
        result = result.child(body(s.t(tr::hub_no_backend())));
    }
    result.child(
        row()
            .w_full()
            .items_center()
            .gap(10.0)
            .child(
                label(
                    s.t(if s.hub.dirty_execution() {
                        tr::hub_unsaved()
                    } else {
                        tr::hub_no_changes()
                    }),
                    11.0,
                    400.0,
                    MUTED,
                )
                .grow(1.0)
                .wrap(),
            )
            .child(
                sk::button_enabled(
                    "hub-save-execution",
                    s.t(tr::hub_save()),
                    None,
                    s.hub.can_save() && !s.hub.locked(),
                    s.hub.can_save() && !s.hub.locked(),
                )
                .w(96.0)
                .h(34.0)
                .on_press(|s: &mut State| {
                    if s.hub.can_save() {
                        s.hub.confirmation = Some(Confirm::Execution);
                    }
                }),
            ),
    )
}
fn inference(s: &State, p: &Package, m: &Model, layer: &mut Vec<El>) -> Option<El> {
    if s.hub.parameters.is_empty() && p.key.package_id != "silero-tts" {
        return None;
    }
    let mut result = group("hub-inference", s.t(tr::hub_inference()));
    for (&k, edit) in &s.hub.parameters {
        let title = s.t(match k {
            InferenceParameter::Steps => tr::hub_steps(),
            InferenceParameter::Seed => tr::hub_seed(),
            InferenceParameter::TokenLimit => tr::hub_token_limit(),
        });
        let key = k.key();
        let (min, max, _) = k.range();
        let dirty = edit.text != m.inference.value(k).to_string();
        result = result.child(line(
            title.clone(),
            Some(format!("{min} – {max}")),
            row()
                .items_center()
                .gap(8.0)
                .child(
                    field(edit, title)
                        .key(format!("hub-param-{key}"))
                        .h(34.0)
                        .w(116.0)
                        .disabled(s.hub.locked())
                        .on_edit(move |s: &mut State| s.hub.parameters.entry(k).or_default()),
                )
                .child(
                    sk::button_enabled(
                        &format!("hub-save-{key}"),
                        s.t(tr::hub_save()),
                        None,
                        false,
                        dirty && !s.hub.locked(),
                    )
                    .w(96.0)
                    .h(34.0)
                    .on_press(move |s: &mut State| s.hub_parameter(k)),
                ),
        ));
    }
    if p.key.package_id == "silero-tts" {
        let character = selector(
            s,
            DetailMenu::Character,
            "hub-character",
            s.t(tr::hub_character()),
            Some(s.hub.voice_character.as_str()),
            CharacterId::ALL
                .into_iter()
                .map(|id| OptionRow::new(id.as_str(), s.t(character_definition(id).name)))
                .collect(),
            220.0,
            layer,
            |s, id| {
                if let Some(id) = CharacterId::parse(id) {
                    s.hub.change_voice_character(id);
                }
            },
        );
        let speaker = selector(
            s,
            DetailMenu::Speaker,
            "hub-speaker",
            s.t(tr::hub_speaker()),
            s.hub.voice_speaker.as_deref(),
            silero_speakers(&m.id)
                .into_iter()
                .map(|v| OptionRow::new(&v, &v))
                .collect(),
            220.0,
            layer,
            |s, id| s.hub.voice_speaker = Some(id.into()),
        );
        let v = m.inference.voice(&m.id, s.hub.voice_character);
        let dirty = s.hub.voice_speaker.as_ref() != Some(&v.speaker)
            || s.hub.voice_pitch.text != v.pitch.to_string();
        result = result
            .child(line(s.t(tr::hub_character()), None, character))
            .child(line(s.t(tr::hub_speaker()), None, speaker))
            .child(line(
                s.t(tr::hub_pitch()),
                None,
                row()
                    .items_center()
                    .gap(8.0)
                    .child(
                        field(&s.hub.voice_pitch, "0".into())
                            .key("hub-pitch")
                            .h(34.0)
                            .w(116.0)
                            .disabled(s.hub.locked())
                            .on_edit(|s: &mut State| &mut s.hub.voice_pitch),
                    )
                    .child(
                        sk::button_enabled(
                            "hub-save-voice",
                            s.t(tr::hub_save()),
                            None,
                            false,
                            dirty && !s.hub.locked(),
                        )
                        .w(96.0)
                        .h(34.0)
                        .on_press(|s: &mut State| s.hub_voice()),
                    ),
            ));
    }
    Some(result)
}
fn weights(s: &State, p: &Package, m: &Model) -> El {
    let mut result = group("hub-weights-section", s.t(tr::hub_model_resources()));
    if !p.verified {
        let key = p.key.clone();
        return result
            .child(body(format!("{} · {}", s.t(tr::hub_package()), mb(p.bytes))).wrap())
            .child(
                primary("hub-install-package", s.t(tr::hub_install_package()))
                    .disabled(s.hub.locked() || !p.supported)
                    .on_press(move |s: &mut State| {
                        if !s.hub.locked() {
                            s.hub_open_recipe(key.clone());
                        }
                    }),
            );
    }
    if !m.artifacts.is_empty() {
        result = result.child(
            button("hub-show-files", s.t(tr::hub_weights_local()))
                .on_press(|s: &mut State| s.hub.show_files = !s.hub.show_files),
        );
    }
    for (arg, required) in m
        .artifacts
        .iter()
        .filter(|(_, required)| *required || s.hub.show_files)
    {
        let key = p.key.clone();
        let model = m.id.clone();
        let argument = arg.clone();
        let arg_remove = arg.clone();
        let filename = s
            .hub
            .paths
            .get(arg)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let title = arg.clone();
        let mut line = row()
            .items_center()
            .gap(8.0)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(label(
                        format!(
                            "{arg} · {}",
                            s.t(if *required {
                                tr::hub_required_file()
                            } else {
                                tr::hub_optional_file()
                            })
                        ),
                        12.0,
                        550.0,
                        TEXT,
                    ))
                    .child(label(&filename, 11.0, 400.0, MUTED).truncate()),
            )
            .child(
                button(&format!("hub-file-{arg}"), s.t(tr::hub_choose_file()))
                    .disabled(s.hub.locked())
                    .on_press_tx(move |s: &mut State, tx| {
                        if s.hub.locked() {
                            return;
                        }
                        let key = key.clone();
                        let model = model.clone();
                        let argument = argument.clone();
                        tx.open_file(
                            FileDialogOptions {
                                title: title.clone(),
                                ..Default::default()
                            },
                            move |s: &mut State, result, _| match result {
                                Ok(Some(path)) => s.hub.change_artifact(
                                    &key,
                                    &model,
                                    argument.clone(),
                                    Some(path),
                                ),
                                Ok(None) => {}
                                Err(e) => s.hub.error = Some(e.to_string()),
                            },
                        );
                    }),
            );
        if !filename.is_empty() {
            let key = p.key.clone();
            let model = m.id.clone();
            line = line.child(
                button(&format!("hub-remove-{arg}"), s.t(tr::hub_remove_file()))
                    .disabled(s.hub.locked())
                    .on_press(move |s: &mut State| {
                        s.hub
                            .change_artifact(&key, &model, arg_remove.clone(), None)
                    }),
            );
        }
        result = result.child(line);
    }
    if let Some((_, bytes)) = &s.hub.review {
        result = result.child(label(
            format!("{} · {}", s.t(tr::hub_weights_size()), mb(*bytes)),
            13.0,
            550.0,
            TEXT,
        ));
    }
    let can_review = m
        .artifacts
        .iter()
        .all(|(arg, required)| !*required || s.hub.paths.contains_key(arg));
    result.child(
        row()
            .items_center()
            .gap(9.0)
            .child(
                label(
                    s.t(if m.readiness.weights_ready {
                        tr::hub_weights()
                    } else {
                        tr::hub_weights_missing()
                    }),
                    12.0,
                    500.0,
                    MUTED,
                )
                .grow(1.0)
                .wrap(),
            )
            .child(
                sk::button_enabled(
                    "hub-review-weights",
                    s.t(tr::hub_weights_plan()),
                    None,
                    false,
                    !s.hub.locked() && can_review,
                )
                .h(34.0)
                .on_press(|s: &mut State| s.hub_review_weights()),
            )
            .child(
                primary_enabled(
                    "hub-install-weights",
                    s.t(tr::hub_weights_install()),
                    !s.hub.locked() && s.hub.reviewed(),
                )
                .h(34.0)
                .on_press(|s: &mut State| s.hub_install_weights()),
            ),
    )
}

fn session(s: &State, p: &Package, m: &Model) -> Option<El> {
    if p.key.package_id == "rvc-v2" && s.hub.session.is_none() {
        return None;
    }
    let action = if let Some(info) = &s.hub.session {
        let id = info.session_id;
        sk::button_enabled(
            "hub-stop-worker",
            s.t(tr::hub_stop()),
            None,
            false,
            !s.hub.locked(),
        )
        .h(34.0)
        .on_press(move |s: &mut State| s.hub_browse(Pending::Stop, WorkerBrowserCommand::Stop(id)))
    } else {
        sk::button_enabled(
            "hub-start-worker",
            s.t(tr::hub_start()),
            None,
            false,
            !s.hub.locked()
                && s.hub.reviewed()
                && m.readiness.weights_ready
                && s.hub
                    .backend()
                    .is_some_and(|b| b.available && b.missing.is_none()),
        )
        .h(34.0)
        .on_press(|s: &mut State| s.hub_start_worker())
    };
    let title = s
        .hub
        .session
        .as_ref()
        .map(|i| format!("{} · {:?}", i.model_id, i.phase))
        .unwrap_or_else(|| s.t(tr::hub_stopped()));
    Some(
        group("hub-session", s.t(tr::hub_diagnostic_worker())).child(line(
            title,
            Some(s.t(if s.hub.session.is_none() && !s.hub.reviewed() {
                tr::hub_diagnostic_review_hint()
            } else {
                tr::hub_manual_start_hint()
            })),
            action,
        )),
    )
}
fn tab(s: &State, value: DetailTab, key: &str, title: String) -> El {
    let active = s.hub.detail_tab == value;
    row()
        .key(key)
        .role("tab")
        .label(&title)
        .checked(active)
        .focusable(true)
        .h(32.0)
        .px(12.0)
        .radius(7.0)
        .center()
        .fill(c(if active { CONTROL } else { TRANSPARENT }))
        .hover_fill(c(SETTINGS_BUTTON_HOVER))
        .child(label(
            title,
            13.0,
            if active { 650.0 } else { 500.0 },
            if active { TEXT } else { MUTED },
        ))
        .on_press(move |s: &mut State| {
            s.hub.detail_menu = None;
            s.hub.detail_tab = value;
        })
}
pub(super) fn view(s: &State, layer: &mut Vec<El>) -> El {
    let title = s
        .hub
        .package()
        .map(|p| p.title.clone())
        .or_else(|| s.hub.selected.as_ref().map(|k| k.package_id.clone()))
        .unwrap_or_default();
    let version = s
        .hub
        .package()
        .map(|p| format!("v{}", p.version))
        .unwrap_or_default();
    let mut content = col().key("hub-detail-content").w_full().gap(14.0);
    if let Some(p) = s.hub.package() {
        if !p.supported {
            content =
                content.child(label(s.t(tr::hub_not_supported()), 13.0, 600.0, DANGER).wrap());
        }
        if let Some(m) = s.hub.model() {
            content = content
                .child(model_selector(s, p, m, layer))
                .child(divider());
            if s.hub.detail_tab == DetailTab::Parameters {
                if !m.receipts.is_empty() {
                    let mut group = group("hub-active-model", s.t(tr::hub_service_selection()));
                    for r in &m.receipts {
                        group = group.child(receipt(s, r));
                    }
                    content = content.child(group).child(divider());
                }
                if p.key.package_id == "silero-tts" && !p.rvc_available {
                    let key = p.key.clone();
                    content = content
                        .child(line(
                            s.t(tr::hub_rvc_conversion()),
                            Some(s.t(tr::hub_rvc_missing())),
                            button("hub-repair-rvc", s.t(tr::hub_rvc_repair()))
                                .h(34.0)
                                .disabled(s.hub.locked())
                                .on_press(move |s: &mut State| {
                                    if !s.hub.locked() {
                                        s.hub_open_recipe(key.clone());
                                    }
                                }),
                        ))
                        .child(divider());
                }
                content = content.child(execution(s, p, layer));
                if let Some(v) = inference(s, p, m, layer) {
                    content = content.child(divider()).child(v);
                }
            } else {
                content = content.child(weights(s, p, m));
                if let Some(v) = session(s, p, m) {
                    content = content.child(divider()).child(v);
                }
            }
            for message in &m.readiness.diagnostics {
                content = content.child(label(message, 12.0, 450.0, MUTED).wrap());
            }
        } else {
            content = content.child(body(s.t(tr::hub_no_models())));
        }
    } else if let Some(key) = &s.hub.selected {
        let key = key.clone();
        content = content.child(body(s.t(tr::hub_issue())).wrap()).child(
            primary("hub-install-pending", s.t(tr::hub_install_package()))
                .disabled(s.hub.locked())
                .on_press(move |s: &mut State| {
                    if !s.hub.locked() {
                        s.hub_open_recipe(key.clone());
                    }
                }),
        );
    }
    col()
        .key("hub-detail")
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .items_center()
        .gap(12.0)
        .child(
            row()
                .w_full()
                .max_w(820.0)
                .items_center()
                .gap(12.0)
                .child(
                    sk::button_enabled(
                        "hub-back",
                        String::new(),
                        Some('\u{f060}'),
                        false,
                        !s.hub.locked(),
                    )
                    .label(s.t(tr::hub_back()))
                    .w(34.0)
                    .h(34.0)
                    .on_press_tx(|s: &mut State, tx| {
                        s.hub_close();
                        tx.instant();
                    }),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(label(title, 21.0, 700.0, TEXT).truncate())
                        .child(label(version, 11.0, 450.0, MUTED)),
                )
                .children(
                    s.hub
                        .package()
                        .map(|p| status(s, p.verified, tr::hub_worker(), tr::hub_available())),
                ),
        )
        .child(
            row()
                .key("hub-detail-tabs")
                .w_full()
                .max_w(820.0)
                .gap(4.0)
                .items_center()
                .child(tab(
                    s,
                    DetailTab::Parameters,
                    "hub-detail-parameters",
                    s.t(tr::hub_open()),
                ))
                .child(tab(
                    s,
                    DetailTab::Resources,
                    "hub-detail-resources",
                    s.t(tr::hub_resources_tab()),
                )),
        )
        .child(
            col()
                .key("hub-detail-scroll")
                .grow(1.0)
                .min_h(0.0)
                .w_full()
                .scroll(ScrollSpec::default())
                .items_center()
                .child(
                    col()
                        .w_full()
                        .max_w(820.0)
                        .min_w(0.0)
                        .padding(18.0)
                        .radius(12.0)
                        .fill(c(PANEL))
                        .border(1.0, c(BORDER))
                        .child(content),
                ),
        )
}
