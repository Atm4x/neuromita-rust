//! AI Hub is a page in the desktop shell, not a second window.
use super::super::{
    components::{action, button, primary},
    hub_state::{Card, Category, Confirm, Model, Package, Pending, Receipt},
    state::State,
    strings as tr,
    theme::*,
};
use crate::desktop_common::runtime::{Command, WorkerBrowserCommand};
use neuromita::{
    ai_runtime::{
        AiService,
        native_worker_package::WorkerBackendDependency,
        native_worker_runtime::{CudaRuntimePlan, TENSORRT_LICENSE_URL, TensorRtRuntimePlan},
    },
    character::CharacterId,
    presentation::ai_hub_catalog::SpeechHubResourceState,
    settings::{InferenceParameter, SpeechModelReference, silero_speakers},
};
use rune::{
    Align, El, FileDialogOptions, ScrollSpec, TextEdit, TextStyle, col, el, row, text_input,
};

fn badge(title: impl Into<String>, color: &str) -> El {
    row()
        .h(24.0)
        .center()
        .px(9.0)
        .radius(7.0)
        .fill(c(CONTROL))
        .border(1.0, c(BORDER))
        .child(label(title, 11.0, 650.0, color))
}
fn choice(key: &str, title: String, selected: bool, enabled: bool) -> El {
    action(key, &title)
        .h(36.0)
        .disabled(!enabled)
        .fill(c(if selected { ACCENT_SOFT } else { CONTROL }))
        .border(1.0, c(if selected { ACCENT_BORDER } else { BORDER }))
        .child(label(title, 12.0, 600.0, if enabled { TEXT } else { SUBTLE }).truncate())
}
fn primary_enabled(key: &str, title: String, enabled: bool) -> El {
    if enabled {
        primary(key, title)
    } else {
        button(key, title).opacity(0.55).disabled(true)
    }
}
fn field(edit: &TextEdit, placeholder: String) -> El {
    text_input(edit, TextStyle::new(13.0, 450.0))
        .single_line()
        .h(38.0)
        .align_y(Align::Center)
        .px(11.0)
        .color(c(TEXT))
        .label(&placeholder)
        .placeholder(placeholder, c(SUBTLE))
        .caret(c(TEXT), c(ACCENT_SOFT))
        .fill(c(CONTROL))
        .radius(9.0)
        .border(1.0, c(BORDER))
        .focus_ring(2.0, 1.0, c(ACCENT_HOVER))
}
fn section(key: &str, title: String) -> El {
    panel()
        .key(key)
        .w_full()
        .padding(16.0)
        .gap(11.0)
        .child(heading(title))
}
fn mb(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
}
fn category_icon(key: &str) -> &'static str {
    match key {
        "tts" => "tts",
        "asr" => "asr",
        "core" => "runtime",
        "rag" => "rag",
        "else" => "extension",
        _ => "hub",
    }
}
fn description(s: &State, card: &Card) -> String {
    s.t(match card.category.as_str() {
        "tts" => tr::hub_synthesis(),
        "asr" => tr::hub_recognition(),
        "rag" => tr::hub_semantic(),
        "core" => tr::hub_runtime_desc(),
        _ if card.id == "rvc-v2" => tr::hub_conversion(),
        _ => tr::hub_beats(),
    })
}
fn status(s: &State, card: &Card) -> (String, &'static str) {
    if card.ready {
        return (s.t(tr::hub_active()), SUCCESS);
    }
    if card.selected {
        return (s.t(tr::hub_selected()), ACCENT_HOVER);
    }
    match card.status {
        SpeechHubResourceState::PackageAndAssets => (s.t(tr::hub_installed()), SUCCESS),
        SpeechHubResourceState::PackageOnly => (s.t(tr::hub_worker()), MUTED),
        SpeechHubResourceState::AssetsOnly => (s.t(tr::hub_weights()), MUTED),
        SpeechHubResourceState::Discovered => (s.t(tr::hub_available()), SUBTLE),
    }
}
fn category_bar(s: &State) -> El {
    row()
        .key("hub-categories")
        .w_full()
        .h(64.0)
        .padding(6.0)
        .gap(5.0)
        .radius(13.0)
        .fill(c(SIDEBAR))
        .border(1.0, c(BORDER))
        .children(Category::ALL.into_iter().map(|category| {
            let selected = s.hub.category == category;
            let count = s
                .hub
                .cards
                .iter()
                .filter(|c| category.accepts(&c.category))
                .count();
            let name = match category {
                Category::Tts => "TTS",
                Category::Asr => "ASR",
                Category::Runtime => "Core",
                Category::Rag => "RAG",
                Category::Other => "Else",
            };
            let subtitle = s.t(category.title());
            action(&format!("hub-category-{}", category.key()), &subtitle)
                .grow(1.0)
                .min_w(0.0)
                .h(50.0)
                .px(8.0)
                .gap(7.0)
                .fill(c(if selected { ACCENT_SOFT } else { TRANSPARENT }))
                .border(1.0, c(if selected { ACCENT_BORDER } else { TRANSPARENT }))
                .child(s.assets.icon(
                    category_icon(category.key()),
                    19.0,
                    if selected { ICON } else { MUTED },
                ))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(label(name, 14.0, 700.0, TEXT))
                        .child(label(subtitle, 10.0, 450.0, MUTED).truncate()),
                )
                .child(badge(
                    count.to_string(),
                    if selected { TEXT } else { MUTED },
                ))
                .on_press(move |s: &mut State| {
                    if !s.hub.locked() {
                        s.hub.category = category;
                    }
                })
        }))
}
fn card_view(s: &State, card: &Card) -> El {
    let (state, ink) = status(s, card);
    let key = format!("hub-card-{}", card.id);
    let mut badges = row().gap(6.0).flex_wrap().child(badge("Rust", RUST));
    if let Some(p) = card
        .key
        .as_ref()
        .and_then(|k| s.hub.packages.iter().find(|p| &p.key == k))
    {
        for backend in &p.backends {
            badges = badges.child(badge(
                backend.title(),
                if backend.available { MUTED } else { SUBTLE },
            ));
        }
        let mut languages = p
            .models
            .iter()
            .map(|m| m.language.as_str())
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>();
        languages.sort_unstable();
        languages.dedup();
        for lang in languages {
            badges = badges.child(badge(lang, ICON));
        }
        badges = badges.child(badge(format!("v{}", p.version), SUBTLE));
    }
    let mut info = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(6.0)
        .child(
            row()
                .items_center()
                .gap(8.0)
                .child(label(&card.title, 17.0, 700.0, TEXT))
                .child(badge(state, ink)),
        )
        .child(label(description(s, card), 12.0, 400.0, MUTED).wrap())
        .child(badges);
    if card.issue.is_some() {
        info = info.child(label(s.t(tr::hub_issue()), 12.0, 500.0, DANGER));
    }
    let mut controls = col().w(156.0).gap(7.0);
    if let Some(package) = &card.key {
        let k = package.clone();
        let id = format!("hub-open-{}", card.id);
        controls = controls.child(
            button(&id, s.t(tr::hub_open()))
                .disabled(s.hub.locked())
                .on_press_tx(move |s: &mut State, tx| {
                    s.hub_open(k.clone());
                    tx.instant();
                }),
        );
        if card.status != SpeechHubResourceState::PackageAndAssets {
            let k = package.clone();
            controls = controls.child(
                primary(&format!("hub-install-{}", card.id), s.t(tr::hub_install()))
                    .disabled(s.hub.locked())
                    .on_press(move |s: &mut State| {
                        if !s.hub.locked() {
                            s.hub.confirmation = Some(Confirm::Package(k.clone()));
                        }
                    }),
            );
        }
    } else if let Some(dependency) = card.dependency {
        controls = controls.child(
            primary(
                &format!("hub-install-{}", card.id),
                s.t(if card.ready {
                    tr::hub_installed()
                } else {
                    tr::hub_install()
                }),
            )
            .disabled(card.ready || s.hub.locked())
            .on_press(move |s: &mut State| {
                if !s.hub.locked() {
                    s.hub.confirmation = Some(Confirm::Runtime(dependency));
                }
            }),
        );
    }
    panel().key(key).w_full().padding(15.0).gap(8.0).child(
        row()
            .items_center()
            .gap(14.0)
            .child(
                el().size(49.0, 49.0)
                    .radius(11.0)
                    .fill(c(ACCENT_SOFT))
                    .center()
                    .child(s.assets.icon(category_icon(&card.category), 25.0, ICON)),
            )
            .child(info)
            .child(controls),
    )
}
fn catalog(s: &State) -> El {
    let mut list = col().key("hub-list").w_full().gap(10.0);
    for card in s.hub.cards.iter().filter(|card| s.hub.filter(card)) {
        list = list.child(card_view(s, card));
    }
    if !s.hub.loaded || !s.hub.cards.iter().any(|card| s.hub.filter(card)) {
        list = list.child(
            panel().w_full().padding(24.0).child(
                body(s.t(if s.hub.loaded {
                    tr::hub_empty_filter()
                } else {
                    tr::hub_wait()
                }))
                .wrap(),
            ),
        );
    }
    col()
        .grow(1.0)
        .min_h(0.0)
        .gap(13.0)
        .child(category_bar(s))
        .child(
            row()
                .items_center()
                .gap(9.0)
                .child(heading(s.t(s.hub.category.title())).grow(1.0))
                .child(
                    field(&s.hub.search, s.t(tr::hub_search()))
                        .key("hub-search")
                        .w(230.0)
                        .on_edit(|s: &mut State| &mut s.hub.search),
                )
                .child(
                    choice(
                        "hub-installed-only",
                        s.t(tr::hub_installed_only()),
                        s.hub.installed_only,
                        !s.hub.locked(),
                    )
                    .on_press(|s: &mut State| s.hub.installed_only = !s.hub.installed_only),
                )
                .child(
                    action("hub-refresh", &s.t(tr::refresh()))
                        .size(38.0, 38.0)
                        .px(0.0)
                        .disabled(s.hub.locked())
                        .child(s.assets.icon("refresh", 17.0, ICON))
                        .on_press(|s: &mut State| {
                            s.hub_submit(Pending::Refresh, Command::RefreshNativeModels)
                        }),
                ),
        )
        .child(
            col()
                .key("hub-catalog-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list),
        )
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
    let mut content = col().gap(9.0);
    let current = r.clone();
    let selected = r.selected;
    content = content.child(
        row()
            .items_center()
            .gap(8.0)
            .child(
                col()
                    .grow(1.0)
                    .gap(3.0)
                    .child(label(name, 14.0, 650.0, TEXT))
                    .child(body(s.t(if r.ready {
                        tr::hub_ready()
                    } else if selected {
                        tr::hub_selected()
                    } else {
                        tr::hub_weights()
                    }))),
            )
            .child(
                primary_enabled(
                    &format!("hub-select-{name}-{}", &r.reference.revision),
                    s.t(
                        if selected
                            && matches!(r.service, AiService::Embedding | AiService::Reranker)
                        {
                            tr::hub_reload()
                        } else if selected {
                            tr::hub_selected()
                        } else {
                            tr::hub_select()
                        },
                    ),
                    r.selectable
                        && (!selected
                            || matches!(r.service, AiService::Embedding | AiService::Reranker))
                        && !s.hub.locked(),
                )
                .on_press(move |s: &mut State| s.hub_select(current.clone())),
            ),
    );
    if r.rvc_required {
        content = content.child(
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
    } else if r.rvc_available {
        let reference = SpeechModelReference::rust(&r.reference.model_id, &r.reference.revision);
        let enabled = r.rvc_enabled;
        content = content.child(
            row()
                .items_center()
                .gap(10.0)
                .child(body(s.t(tr::hub_rvc_conversion())).grow(1.0))
                .child(
                    choice(
                        "hub-rvc-toggle",
                        s.t(if enabled {
                            tr::hub_rvc_on()
                        } else {
                            tr::hub_rvc_off()
                        }),
                        enabled,
                        !s.hub.locked(),
                    )
                    .on_press(move |s: &mut State| {
                        s.hub_submit(
                            Pending::VoiceConversion,
                            Command::SetVoiceConversion(reference.clone(), !enabled),
                        )
                    }),
                ),
        );
    }
    content
}
fn model_section(s: &State, p: &Package, m: &Model) -> El {
    let mut models = row().gap(8.0).flex_wrap();
    for model in &p.models {
        let id = model.id.clone();
        models = models.child(
            choice(
                &format!("hub-model-{id}"),
                model.title.clone(),
                m.id == id,
                !s.hub.locked(),
            )
            .on_press(move |s: &mut State| s.hub.select_model(id.clone())),
        );
    }
    let mut result = section("hub-model-section", s.t(tr::hub_models()))
        .child(body(s.t(tr::hub_model_hint())).wrap())
        .child(models)
        .child(
            row()
                .gap(7.0)
                .child(badge(
                    s.t(if m.readiness.weights_ready {
                        tr::hub_weights()
                    } else {
                        tr::hub_not_ready()
                    }),
                    if m.readiness.weights_ready {
                        SUCCESS
                    } else {
                        MUTED
                    },
                ))
                .children((!m.language.is_empty()).then(|| badge(&m.language, ICON))),
        );
    for r in &m.receipts {
        result = result.child(divider()).child(receipt(s, r));
    }
    if p.key.package_id == "silero-tts" && !p.rvc_available {
        let key = p.key.clone();
        result = result
            .child(divider())
            .child(label(s.t(tr::hub_rvc_missing()), 13.0, 500.0, DANGER).wrap())
            .child(
                primary("hub-repair-rvc", s.t(tr::hub_rvc_repair()))
                    .disabled(s.hub.locked())
                    .on_press(move |s: &mut State| {
                        if !s.hub.locked() {
                            s.hub.confirmation = Some(Confirm::Package(key.clone()));
                        }
                    }),
            );
    }
    result
}
fn weights(s: &State, p: &Package, m: &Model) -> El {
    let mut result = section("hub-weights-section", s.t(tr::hub_weights()));
    if !p.verified {
        let key = p.key.clone();
        return result
            .child(body(format!("{} · {}", s.t(tr::hub_package()), mb(p.bytes))).wrap())
            .child(
                primary("hub-install-package", s.t(tr::hub_install_package()))
                    .disabled(s.hub.locked() || !p.supported)
                    .on_press(move |s: &mut State| {
                        if !s.hub.locked() {
                            s.hub.confirmation = Some(Confirm::Package(key.clone()));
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
            600.0,
            SUCCESS,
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
                body(s.t(if m.readiness.weights_ready {
                    tr::hub_weights()
                } else {
                    tr::hub_not_ready()
                }))
                .grow(1.0)
                .wrap(),
            )
            .child(
                button("hub-review-weights", s.t(tr::hub_weights_plan()))
                    .disabled(s.hub.locked() || !can_review)
                    .on_press(|s: &mut State| s.hub_review_weights()),
            )
            .child(
                primary_enabled(
                    "hub-install-weights",
                    s.t(tr::hub_weights_install()),
                    !s.hub.locked() && s.hub.reviewed(),
                )
                .on_press(|s: &mut State| s.hub_install_weights()),
            ),
    )
}
fn execution(s: &State, p: &Package) -> El {
    let mut backends = row().gap(8.0).flex_wrap();
    for b in &p.backends {
        let id = b.id;
        backends = backends.child(
            choice(
                &format!("hub-backend-{}", id.as_str()),
                b.title().into(),
                s.hub.backend == Some(id),
                b.available && !s.hub.locked(),
            )
            .on_press(move |s: &mut State| s.hub.choose_backend(id)),
        );
    }
    let mut result = section("hub-execution", s.t(tr::hub_execution()))
        .child(body(s.t(tr::hub_execution_hint())).wrap())
        .child(label(s.t(tr::hub_backend()), 13.0, 600.0, TEXT))
        .child(backends);
    if let Some(b) = s.hub.backend() {
        if b.gpu {
            let mut options = row().gap(7.0).flex_wrap().child(
                choice(
                    "hub-gpu-auto",
                    s.t(tr::hub_automatic()),
                    s.hub.gpu.is_none(),
                    !s.hub.locked(),
                )
                .on_press(|s: &mut State| s.hub.gpu = None),
            );
            for (id, name) in &b.adapters {
                let id = id.clone();
                options = options.child(
                    choice(
                        &format!("hub-gpu-{id}"),
                        name.clone(),
                        s.hub.gpu.as_ref() == Some(&id),
                        !s.hub.locked(),
                    )
                    .on_press(move |s: &mut State| {
                        if !s.hub.locked() {
                            s.hub.gpu = Some(id.clone());
                        }
                    }),
                );
            }
            result = result.child(
                col()
                    .key("hub-gpu-section")
                    .gap(7.0)
                    .child(label(s.t(tr::hub_gpu()), 13.0, 600.0, TEXT))
                    .child(options),
            );
        }
        if let Some(dep) = b.missing {
            result = result.child(
                row()
                    .gap(10.0)
                    .items_center()
                    .child(
                        label(s.t(tr::hub_runtime_missing()), 12.0, 550.0, DANGER)
                            .grow(1.0)
                            .wrap(),
                    )
                    .child(
                        primary("hub-runtime-install", s.t(tr::hub_install()))
                            .disabled(s.hub.locked())
                            .on_press(move |s: &mut State| {
                                if !s.hub.locked() {
                                    s.hub.confirmation = Some(Confirm::Runtime(dep));
                                }
                            }),
                    ),
            );
        }
        for error in &b.errors {
            result = result.child(label(error, 12.0, 400.0, DANGER).wrap());
        }
    } else {
        result = result.child(body(s.t(tr::hub_no_backend())));
    }
    result
}
fn inference(s: &State, p: &Package, m: &Model, layer: &mut Vec<El>) -> Option<El> {
    if s.hub.parameters.is_empty() && p.key.package_id != "silero-tts" {
        return None;
    }
    let mut result = section("hub-inference", s.t(tr::hub_inference()));
    for (&k, edit) in &s.hub.parameters {
        let title = s.t(match k {
            InferenceParameter::Steps => tr::hub_steps(),
            InferenceParameter::Seed => tr::hub_seed(),
            InferenceParameter::TokenLimit => tr::hub_token_limit(),
        });
        let key = k.key();
        let (min, max, _) = k.range();
        result = result.child(
            row()
                .items_center()
                .gap(9.0)
                .child(
                    col()
                        .grow(1.0)
                        .gap(3.0)
                        .child(label(&title, 13.0, 600.0, TEXT))
                        .child(label(format!("{min} – {max}"), 11.0, 400.0, MUTED)),
                )
                .child(
                    field(edit, title)
                        .key(format!("hub-param-{key}"))
                        .w(130.0)
                        .disabled(s.hub.locked())
                        .on_edit(move |s: &mut State| s.hub.parameters.entry(k).or_default()),
                )
                .child(
                    button(&format!("hub-save-{key}"), s.t(tr::hub_save()))
                        .disabled(s.hub.locked())
                        .on_press(move |s: &mut State| s.hub_parameter(k)),
                ),
        );
    }
    if p.key.package_id == "silero-tts" {
        result = result
            .child(divider())
            .child(heading(s.t(tr::hub_voices())))
            .child(body(s.t(tr::hub_character())))
            .child(
                row()
                    .gap(6.0)
                    .flex_wrap()
                    .children(CharacterId::ALL.into_iter().map(|id| {
                        choice(
                            &format!("hub-voice-{}", id.as_str()),
                            id.to_string(),
                            s.hub.voice_character == id,
                            !s.hub.locked(),
                        )
                        .on_press(move |s: &mut State| {
                            if !s.hub.locked() {
                                s.hub.change_voice_character(id);
                            }
                        })
                    })),
            )
            .child(body(s.t(tr::hub_speaker())))
            .child(
                rune_kit::Select::new("hub-speaker", &silero_speakers(&m.id))
                    .appearance(rune_kit::SelectAppearance::Field)
                    .width(260.0)
                    .label(s.t(tr::hub_speaker()))
                    .current(s.hub.voice_speaker.as_deref())
                    .open(s.hub.speaker_open)
                    .disabled(s.hub.locked())
                    .on_toggle(|s: &mut State| s.hub.speaker_open = !s.hub.speaker_open)
                    .on_close(|s: &mut State| s.hub.speaker_open = false)
                    .on_choose(|s: &mut State, value: &str, _| {
                        s.hub.voice_speaker = Some(value.into());
                        s.hub.speaker_open = false;
                    })
                    .build(&super::super::theme::kit(), layer),
            )
            .child(
                row()
                    .items_center()
                    .gap(9.0)
                    .child(body(s.t(tr::hub_pitch())).grow(1.0).wrap())
                    .child(
                        field(&s.hub.voice_pitch, "0".into())
                            .key("hub-pitch")
                            .w(100.0)
                            .disabled(s.hub.locked())
                            .on_edit(|s: &mut State| &mut s.hub.voice_pitch),
                    )
                    .child(
                        button("hub-save-voice", s.t(tr::hub_save()))
                            .disabled(s.hub.locked())
                            .on_press(|s: &mut State| s.hub_voice()),
                    ),
            );
    }
    Some(result)
}
fn detail(s: &State, layer: &mut Vec<El>) -> El {
    let mut content = col().w_full().gap(12.0);
    let title = s
        .hub
        .package()
        .map(|p| p.title.clone())
        .or_else(|| s.hub.selected.as_ref().map(|k| k.package_id.clone()))
        .unwrap_or_default();
    if let Some(p) = s.hub.package() {
        content = content.child(
            row()
                .items_center()
                .gap(8.0)
                .child(badge(format!("v{}", p.version), MUTED))
                .child(badge("Rust", RUST))
                .child(badge(
                    s.t(if p.verified {
                        tr::hub_worker()
                    } else {
                        tr::hub_available()
                    }),
                    if p.verified { SUCCESS } else { MUTED },
                )),
        );
        if !p.supported {
            content = content.child(label(s.t(tr::hub_not_supported()), 13.0, 600.0, DANGER));
        }
        if let Some(m) = s.hub.model() {
            content = content
                .child(model_section(s, p, m))
                .child(execution(s, p))
                .child(weights(s, p, m));
            if let Some(v) = inference(s, p, m, layer) {
                content = content.child(v);
            }
            for message in &m.readiness.diagnostics {
                content = content.child(label(message, 12.0, 450.0, MUTED).wrap());
            }
            let mut session = section("hub-session", s.t(tr::hub_status()))
                .child(body(s.t(tr::hub_manual_start_hint())).wrap());
            if let Some(session_info) = &s.hub.session {
                let id = session_info.session_id;
                session = session.child(
                    row()
                        .items_center()
                        .gap(10.0)
                        .child(
                            label(
                                format!("{} · {:?}", session_info.model_id, session_info.phase),
                                13.0,
                                600.0,
                                SUCCESS,
                            )
                            .grow(1.0),
                        )
                        .child(
                            button("hub-stop-worker", s.t(tr::hub_stop()))
                                .disabled(s.hub.locked())
                                .on_press(move |s: &mut State| {
                                    s.hub_browse(Pending::Stop, WorkerBrowserCommand::Stop(id))
                                }),
                        ),
                );
            } else if p.key.package_id != "rvc-v2" {
                session = session.child(
                    button("hub-start-worker", s.t(tr::hub_start()))
                        .disabled(
                            s.hub.locked()
                                || !s.hub.reviewed()
                                || !m.readiness.weights_ready
                                || !s
                                    .hub
                                    .backend()
                                    .is_some_and(|b| b.available && b.missing.is_none()),
                        )
                        .on_press(|s: &mut State| s.hub_start_worker()),
                );
            }
            if p.key.package_id != "rvc-v2" || s.hub.session.is_some() {
                content = content.child(session);
            }
        } else {
            content = content.child(body(s.t(tr::hub_no_models())));
        }
    } else if let Some(key) = &s.hub.selected {
        let key = key.clone();
        content = content.child(
            panel()
                .padding(18.0)
                .gap(10.0)
                .child(body(s.t(tr::hub_issue())).wrap())
                .child(
                    primary("hub-install-pending", s.t(tr::hub_install_package()))
                        .disabled(s.hub.locked())
                        .on_press(move |s: &mut State| {
                            if !s.hub.locked() {
                                s.hub.confirmation = Some(Confirm::Package(key.clone()));
                            }
                        }),
                ),
        );
    }
    col()
        .key("hub-detail")
        .grow(1.0)
        .min_h(0.0)
        .gap(12.0)
        .child(
            row()
                .items_center()
                .gap(12.0)
                .child(
                    button("hub-back", s.t(tr::hub_back()))
                        .disabled(s.hub.locked())
                        .on_press_tx(|s: &mut State, tx| {
                            s.hub_close();
                            tx.instant();
                        }),
                )
                .child(heading(title).grow(1.0)),
        )
        .child(
            col()
                .key("hub-detail-scroll")
                .grow(1.0)
                .min_h(0.0)
                .w_full()
                .scroll(ScrollSpec::default())
                .child(content),
        )
        .child(
            row()
                .key("hub-detail-footer")
                .h(49.0)
                .w_full()
                .items_center()
                .gap(9.0)
                .child(
                    body(s.t(if s.hub.dirty_execution() {
                        tr::hub_unsaved()
                    } else {
                        tr::hub_no_changes()
                    }))
                    .grow(1.0)
                    .wrap(),
                )
                .child(
                    primary_enabled(
                        "hub-save-execution",
                        s.t(tr::hub_save()),
                        s.hub.can_save() && !s.hub.locked(),
                    )
                    .w(148.0)
                    .on_press(|s: &mut State| {
                        if s.hub.can_save() {
                            s.hub.confirmation = Some(Confirm::Execution);
                        }
                    }),
                ),
        )
}
fn confirm(s: &State, confirm: &Confirm) -> El {
    let (title, details) = match confirm {
        Confirm::Package(key) => (
            s.t(tr::hub_confirm_install()),
            s.hub
                .packages
                .iter()
                .find(|p| &p.key == key)
                .map(|p| format!("{} · {}", p.title, mb(p.bytes)))
                .unwrap_or_else(|| key.package_id.clone()),
        ),
        Confirm::Runtime(dep) => (
            s.t(tr::hub_confirm_runtime()),
            match dep {
                WorkerBackendDependency::CudaRuntime => format!(
                    "CUDA Runtime · {}",
                    mb(CudaRuntimePlan::download_size_bytes())
                ),
                WorkerBackendDependency::TensorRtRtx => format!(
                    "TensorRT-RTX · {}",
                    mb(TensorRtRuntimePlan::download_size_bytes())
                ),
            },
        ),
        Confirm::Execution => (s.t(tr::hub_confirm_execution()), String::new()),
        Confirm::Discard => (s.t(tr::hub_discard()), String::new()),
        Confirm::Model(id) => (s.t(tr::hub_unsaved()), id.clone()),
        Confirm::Character(id) => (s.t(tr::hub_unsaved()), id.to_string()),
    };
    let trt = matches!(
        confirm,
        Confirm::Runtime(WorkerBackendDependency::TensorRtRtx)
    );
    let mut result = panel()
        .key("hub-confirmation")
        .w_full()
        .padding(14.0)
        .gap(9.0)
        .border(1.0, c(ACCENT_BORDER))
        .child(label(title, 14.0, 650.0, TEXT).wrap())
        .child(body(details).wrap());
    if trt {
        result = result.child(
            button("hub-runtime-license", s.t(tr::hub_license())).on_press_tx(
                |_: &mut State, tx| {
                    let _ = tx.open_url(TENSORRT_LICENSE_URL);
                },
            ),
        );
    }
    result.child(
        row()
            .justify_end()
            .gap(9.0)
            .child(
                button("hub-confirm-cancel", s.t(tr::hub_cancel()))
                    .on_press(|s: &mut State| s.hub.confirmation = None),
            )
            .child(
                primary(
                    "hub-confirm-accept",
                    s.t(if trt {
                        tr::hub_accept_install()
                    } else {
                        tr::hub_confirm()
                    }),
                )
                .on_press(|s: &mut State| s.hub_confirm()),
            ),
    )
}
pub fn view(s: &State) -> El {
    let mut page = col()
        .key("page-hub")
        .w_full()
        .h_full()
        .padding(24.0)
        .gap(12.0)
        .fill(c(BACKGROUND))
        .child(
            row()
                .key("hub-header")
                .items_center()
                .gap(12.0)
                .child(
                    el().size(44.0, 44.0)
                        .radius(11.0)
                        .fill(c(ACCENT_SOFT))
                        .border(1.0, c(ACCENT_BORDER))
                        .center()
                        .child(s.assets.icon("hub", 24.0, ICON)),
                )
                .child(
                    col()
                        .grow(1.0)
                        .gap(3.0)
                        .child(label("AI Hub", 24.0, 750.0, TEXT))
                        .child(body(s.t(tr::hub_subtitle())).wrap()),
                )
                .child(if s.preview {
                    badge(s.t(tr::hub_preview_data()), SUBTLE)
                } else {
                    badge(
                        format!("{} {}", s.t(tr::hub_model_count()), s.hub.cards.len()),
                        MUTED,
                    )
                }),
        )
        .child(divider());
    if let Some(error) = &s.hub.error {
        page = page.child(
            panel()
                .padding(10.0)
                .border(1.0, c(DANGER))
                .child(label(error, 12.0, 500.0, DANGER).wrap()),
        );
    }
    if let Some(notice) = &s.hub.notice {
        page = page.child(label(s.t(notice.clone()), 12.0, 550.0, SUCCESS).wrap());
    }
    if s.hub.pending.is_some() {
        page = page.child(label(s.t(tr::hub_working()), 12.0, 500.0, MUTED));
    }
    if let Some((summary, percent, true)) = &s.hub.download {
        page = page.child(
            panel()
                .padding(11.0)
                .gap(6.0)
                .child(
                    row()
                        .items_center()
                        .gap(9.0)
                        .child(label(summary, 12.0, 550.0, TEXT).grow(1.0).wrap())
                        .child(label(format!("{percent}%"), 12.0, 650.0, TEXT))
                        .child(
                            button("hub-cancel-download", s.t(tr::hub_cancel_download())).on_press(
                                |s: &mut State| {
                                    s.dispatch(Command::CancelNativePackageInstall);
                                },
                            ),
                        ),
                )
                .child(
                    el().w_full().h(5.0).radius(3.0).fill(c(CONTROL)).child(
                        el().h(5.0)
                            .w_frac(*percent as f32 / 100.0)
                            .radius(3.0)
                            .fill(c(ACCENT)),
                    ),
                ),
        );
    }
    if let Some(c) = &s.hub.confirmation {
        page = page.child(confirm(s, c));
    }
    let mut layer = Vec::new();
    let content = page.child(if s.hub.selected.is_some() {
        detail(s, &mut layer)
    } else {
        catalog(s)
    });
    rune_kit::root(content, layer)
}
