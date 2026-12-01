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
    presentation::ai_hub_catalog::{SpeechHubResourceState, worker_label},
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
        .child(label(title, 11.0, 650.0, color).align(Align::Center).align_y(Align::Center))
}
fn choice(key: &str, title: String, selected: bool, enabled: bool) -> El {
    action(key, &title)
        .h(36.0)
        .disabled(!enabled)
        .fill(c(if selected { ACCENT_SOFT } else { CONTROL }))
        .border(1.0, c(if selected { ACCENT_BORDER } else { BORDER }))
        .child(label(title, 12.0, 600.0, if enabled { TEXT } else { SUBTLE }).align(Align::Center).align_y(Align::Center).truncate())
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
        "voices" => "tts",
        _ => "hub",
    }
}
fn description(s: &State, card: &Card) -> String {
    s.t(match card.id.as_str() {
        "f5-tts" => tr::hub_desc_f5(),
        "fish-speech-1.5" => tr::hub_desc_fish(),
        "omnivoice" => tr::hub_desc_omni(),
        "silero-tts" => tr::hub_desc_silero(),
        "gigaam-v3" => tr::hub_desc_gigaam(),
        "whisper" => tr::hub_desc_whisper(),
        "semantic" => tr::hub_desc_semantic(),
        "beat-this" => tr::hub_desc_beat(),
        "rvc-v2" => tr::hub_desc_rvc(),
        _ => tr::hub_runtime_desc(),
    })
}
fn language_name(value: &str) -> &str {
    match value {
        "MULTI" => "Multilingual",
        other => other,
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
            let count = if category == Category::Voices {
                s.inventory.as_ref().map_or(0, |c| c.voice_sets.len() + c.available_voice_sets.iter().filter(|v| !c.voice_sets.iter().any(|i| i.identity == v.identity)).count())
            } else { s.hub.cards.iter().filter(|c| category.accepts(&c.category)).count() };
            let name = match category {
                Category::Tts => "TTS",
                Category::Asr => "ASR",
                Category::Runtime => "Core",
                Category::Rag => "RAG",
                Category::Other => "Else",
                Category::Voices => "VoiceSet",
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
    let key = format!("hub-card-{}", card.id);
    let package = card
        .key
        .as_ref()
        .and_then(|k| s.hub.packages.iter().find(|p| &p.key == k));
    let installed = card.status == SpeechHubResourceState::PackageAndAssets;
    let mut backends = Vec::new();
    let mut languages = Vec::new();
    if let Some(p) = package {
        for backend in &p.backends {
            if !backends.contains(&backend.title()) {
                backends.push(backend.title());
            }
        }
        for model in &p.models {
            let lang = language_name(&model.language);
            if !lang.is_empty() && !languages.contains(&lang) {
                languages.push(lang);
            }
        }
    }
    if languages.contains(&"Multilingual") {
        languages.retain(|v| *v == "Multilingual");
    }
    let mut title = row()
        .items_center()
        .gap(8.0)
        .child(label(&card.title, 15.0, 650.0, TEXT).truncate());
    if let Some(p) = package {
        title = title.child(label(format!("v{}", p.version), 11.0, 400.0, SUBTLE));
    }
    let info = col().grow(1.0).min_w(0.0).gap(4.0).child(title).child(
        label(
            if card.issue.is_some() {
                s.t(tr::hub_issue())
            } else {
                description(s, card)
            },
            12.0,
            400.0,
            if card.issue.is_some() { DANGER } else { MUTED },
        )
        .truncate(),
    );
    let metadata = col()
        .w(180.0)
        .min_w(0.0)
        .gap(4.0)
        .child(label(backends.join(" · "), 12.0, 600.0, ICON).truncate())
        .child(label(languages.join(" / "), 12.0, 400.0, MUTED).truncate());
    let mut controls = row()
        .key("hub-card-controls")
        .items_center()
        .gap(6.0)
        .w(176.0)
        .justify_end();
    if let Some(key) = &card.key {
        if installed {
            controls = controls.child(
                row()
                    .w(132.0)
                    .h(36.0)
                    .center()
                    .gap(6.0)
                    .child(s.assets.icon("check", 12.0, SUCCESS))
                    .child(label(s.t(tr::hub_installed()), 12.0, 550.0, SUCCESS).truncate()),
            );
        } else {
            let k = key.clone();
            controls = controls.child(
                primary(&format!("hub-install-{}", card.id), s.t(tr::hub_install()))
                    .w(132.0)
                    .h(36.0)
                    .disabled(s.hub.locked())
                    .on_press(move |s: &mut State| {
                        if !s.hub.locked() {
                            s.hub_open_recipe(k.clone());
                        }
                    }),
            );
        }
        let k = key.clone();
        controls = controls.child(
            action(&format!("hub-open-{}", card.id), &s.t(tr::hub_open()))
                .size(36.0, 36.0)
                .px(0.0)
                .disabled(s.hub.locked())
                .child(s.assets.icon("settings", 16.0, ICON))
                .on_press_tx(move |s: &mut State, tx| {
                    s.hub_open(k.clone());
                    tx.instant();
                }),
        );
    } else if let Some(dependency) = card.dependency {
        controls = controls.child(
            primary(
                &format!("hub-install-{}", card.id),
                s.t(if installed {
                    tr::hub_installed()
                } else {
                    tr::hub_install()
                }),
            )
            .w(132.0)
            .h(36.0)
            .disabled(installed || s.hub.locked())
            .on_press(move |s: &mut State| {
                if !s.hub.locked() {
                    s.hub.confirmation = Some(Confirm::Runtime(dependency));
                }
            }),
        );
    }
    panel().key(key).w_full().h(70.0).padding(10.0).child(
        row()
            .h_full()
            .items_center()
            .gap(12.0)
            .child(
                el().size(44.0, 44.0)
                    .radius(10.0)
                    .fill(c(ACCENT_SOFT))
                    .center()
                    .child(s.assets.icon(category_icon(&card.category), 23.0, ICON)),
            )
            .child(info)
            .child(metadata)
            .child(controls),
    )
}
fn voice_set_catalog(s: &State) -> El {
    let mut list = col().w_full().gap(10.0);
    if let Some(inventory) = &s.inventory {
        let installed = &inventory.voice_sets;
        for set in installed.iter().chain(inventory.available_voice_sets.iter().filter(|v| !installed.iter().any(|i| i.identity == v.identity))) {
            let ready = installed.iter().any(|i| i.identity == set.identity);
            let identity = set.identity.clone();
            list = list.child(panel().w_full().padding(14.0).child(row().items_center().gap(10.0)
                .child(col().grow(1.0).gap(4.0).child(label(&set.name, 16.0, 650.0, TEXT)).child(body(format!("{} · {}", set.locale, set.version))))
                .child(if ready { badge(s.t(tr::hub_installed()), SUCCESS) } else { primary_enabled(&format!("hub-voice-set-{}-{}", identity.id, identity.revision), s.t(tr::hub_install()), !s.hub.locked()).on_press(move |s: &mut State| s.hub_submit(Pending::VoiceSet, Command::PreviewVoiceSet(identity.clone()))) })));
        }
        if installed.is_empty() && inventory.available_voice_sets.is_empty() { list = list.child(body(s.t(tr::hub_empty_filter()))); }
        for error in &inventory.voice_set_issues { list = list.child(label(error, 12.0, 500.0, MUTED).wrap()); }
    }
    col().grow(1.0).min_h(0.0).gap(12.0).child(category_bar(s))
        .child(row().items_center().gap(9.0).child(heading(s.t(tr::hub_voice_sets())).grow(1.0))
            .child(button("hub-voice-set-refresh", s.t(tr::refresh())).disabled(s.hub.locked()).on_press(|s: &mut State| s.hub_submit(Pending::VoiceSet, Command::RefreshVoiceSets)))
            .child(button("hub-voice-set-import", s.t(tr::hub_voice_set_import())).disabled(s.hub.locked()).on_press_tx(|_: &mut State, tx| {
                tx.open_file(FileDialogOptions { title: "VoiceSet (.tar)".into(), ..Default::default() }, |s: &mut State, result, _| match result {
                    Ok(Some(path)) => s.hub_submit(Pending::VoiceSet, Command::ImportVoiceSet(path)),
                    Ok(None) => {}, Err(error) => s.hub.error = Some(error.to_string()),
                });
            })))
        .child(body(s.t(tr::hub_voice_set_whole())).wrap())
        .child(col().grow(1.0).min_h(0.0).w_full().scroll(ScrollSpec::default()).child(list))
}
fn catalog(s: &State) -> El {
    if s.hub.category == Category::Voices { return voice_set_catalog(s); }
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
                    action("hub-installed-only", &s.t(tr::hub_installed_only()))
                        .role("checkbox")
                        .checked(s.hub.installed_only)
                        .h(38.0)
                        .fill(c(TRANSPARENT))
                        .border(1.0, c(TRANSPARENT))
                        .disabled(s.hub.locked())
                        .child(
                            el().size(17.0, 17.0)
                                .radius(4.0)
                                .center()
                                .fill(c(if s.hub.installed_only {
                                    ACCENT
                                } else {
                                    CONTROL
                                }))
                                .border(
                                    1.0,
                                    c(if s.hub.installed_only {
                                        ACCENT_HOVER
                                    } else {
                                        BORDER
                                    }),
                                )
                                .children(
                                    s.hub
                                        .installed_only
                                        .then(|| s.assets.icon("check", 12.0, TEXT)),
                                ),
                        )
                        .child(label(s.t(tr::hub_installed_only()), 12.0, 500.0, TEXT))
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
    } else if r.rvc_available || r.rvc_enabled {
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
fn model_section(s: &State, p: &Package, m: &Model, layer: &mut Vec<El>) -> El {
    let options = p
        .models
        .iter()
        .map(|model| {
            let mut option = rune_kit::ComboboxOption::new(&model.id, &model.title);
            option.detail = language_name(&model.language).into();
            option
        })
        .collect::<Vec<_>>();
    let models = rune_kit::Combobox::new(
        "hub-model",
        &s.hub.model_combo,
        &options,
        |s: &mut State| &mut s.hub.model_combo,
    )
    .label(s.t(tr::hub_model()))
    .current(Some(&m.id))
    .search_placeholder(s.t(tr::hub_search()))
    .search_label(s.t(tr::hub_search()))
    .empty_message(s.t(tr::hub_empty_filter()))
    .width(360.0)
    .max_height(280.0)
    .disabled(s.hub.locked())
    .on_choose(|s: &mut State, id, _| s.hub.select_model(id.into()))
    .build(&super::super::theme::kit(), layer);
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
                .children(
                    (!m.language.is_empty()).then(|| badge(language_name(&m.language), ICON)),
                ),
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
                            s.hub_open_recipe(key.clone());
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
                rune_kit::Combobox::new(
                    "hub-speaker",
                    &s.hub.speaker_combo,
                    &silero_speakers(&m.id)
                        .into_iter()
                        .map(|v| rune_kit::ComboboxOption::new(&v, &v))
                        .collect::<Vec<_>>(),
                    |s: &mut State| &mut s.hub.speaker_combo,
                )
                .width(300.0)
                .max_height(280.0)
                .label(s.t(tr::hub_speaker()))
                .search_placeholder(s.t(tr::hub_search()))
                .search_label(s.t(tr::hub_search()))
                .empty_message(s.t(tr::hub_empty_filter()))
                .current(s.hub.voice_speaker.as_deref())
                .disabled(s.hub.locked())
                .on_choose(|s: &mut State, value: &str, _| {
                    s.hub.voice_speaker = Some(value.into());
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
                .child(label(format!("v{}", p.version), 12.0, 400.0, SUBTLE))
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
                .child(model_section(s, p, m, layer))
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
                                s.hub_open_recipe(key.clone());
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
fn recipe_progress(s: &State) -> El {
    let mut result = col().w_full().gap(9.0).child(body(s.t(tr::hub_working())));
    if let Some((summary, percent, true)) = &s.hub.download {
        result = result.child(row().items_center().child(body(summary).grow(1.0).wrap()).child(label(format!("{percent}%"), 13.0, 650.0, TEXT)))
            .child(el().w_full().h(5.0).radius(3.0).fill(c(CONTROL)).child(el().h(5.0).w_frac(*percent as f32 / 100.0).radius(3.0).fill(c(ACCENT))));
    }
    result
}
fn recipe_review(s: &State, _layer: &mut Vec<El>) -> El {
    let Some(selection) = &s.hub.recipe_selection else {
        return col().w_full().gap(10.0).child(label(s.t(tr::hub_recipe_preparing()), 17.0, 650.0, TEXT))
            .child(if let Some(error) = &s.hub.error { label(error, 12.0, 500.0, DANGER).wrap() } else { recipe_progress(s) });
    };
    let Some(package) = s.hub.packages.iter().find(|p| p.key.package_id == selection.package_id && p.key.archive_sha256 == selection.archive_sha256) else { return body(s.t(tr::hub_issue())); };
    let busy = s.hub.busy();
    let mut result = col().w_full().gap(10.0)
        .child(row().items_center().gap(9.0).child(label(&package.title, 19.0, 650.0, TEXT).grow(1.0)).child(badge(s.t(tr::hub_installed()), SUCCESS)))
        .child(heading(s.t(tr::hub_models())));
    for model in &package.models {
        let id = model.id.clone();
        let checked = selection.model_ids.contains(&id);
        let enabled = !busy && selection.package_id != "rvc-v2" && model.artifacts.iter().all(|(_, required)| !required);
        result = result.child(row().key(format!("hub-recipe-model-{id}")).role("checkbox").label(&model.title).checked(checked).focusable(enabled).disabled(!enabled).items_center().gap(10.0)
            .child(el().size(20.0, 20.0).radius(5.0).center().border(1.0, c(ACCENT_BORDER)).fill(c(if checked { ACCENT } else { CONTROL })).children(checked.then(|| s.assets.icon("check", 12.0, TEXT))))
            .child(body(&model.title).grow(1.0).wrap())
            .on_press(move |s: &mut State| {
                if let Some(selection) = &mut s.hub.recipe_selection {
                    if selection.model_ids.contains(&id) { selection.model_ids.retain(|model| model != &id); } else { selection.model_ids.push(id.clone()); selection.model_ids.sort(); }
                }
                s.hub_review_recipe();
            }));
    }
    if matches!(selection.package_id.as_str(), "silero-tts" | "f5-tts" | "fish-speech-1.5" | "omnivoice") {
        let title = s.t(tr::hub_recipe_rvc());
        result = result.child(divider()).child(row().key("hub-recipe-rvc").role("checkbox").label(&title).checked(selection.include_rvc).focusable(!busy).disabled(busy).items_center().gap(10.0)
            .child(el().size(20.0, 20.0).radius(5.0).center().border(1.0, c(ACCENT_BORDER)).fill(c(if selection.include_rvc { ACCENT } else { CONTROL })).children(selection.include_rvc.then(|| s.assets.icon("check", 12.0, TEXT))))
            .child(body(title).wrap()).on_press(|s: &mut State| { if let Some(selection) = &mut s.hub.recipe_selection { selection.include_rvc = !selection.include_rvc; } s.hub_review_recipe(); }));
    }
    if let Some(plan) = &s.hub.recipe_plan {
        let line = |title: String, size: String, installed: bool| {
            row().w_full().items_center().gap(8.0).child(label(title, 13.0, 550.0, TEXT).grow(1.0).wrap())
                .child(badge(if installed { s.t(tr::hub_installed()) } else { size }, if installed { SUCCESS } else { MUTED }))
        };
        result = result.child(divider()).child(label(format!("{} · {}{}", s.t(tr::hub_weights_size()), mb(plan.download_bytes()), if plan.pending_rvc.is_some() { "+" } else { "" }), 14.0, 650.0, TEXT));
        for entry in &plan.entries {
            let title = format!("{} {}", worker_label(&entry.package.package_id).0, entry.package.package_version);
            let mut branch = col().w_full().gap(5.0).padding(8.0).radius(7.0).fill(c(CONTROL)).child(line(title, if entry.archive_cached { s.t(tr::hub_recipe_cached()) } else { mb(entry.package.archive.size_bytes) }, entry.installed));
            for model in &entry.models { branch = branch.child(row().px(14.0).child(line(format!("└ {}", model.title), mb(model.bytes), model.installed))); }
            result = result.child(branch);
        }
        if let Some(package) = &plan.pending_rvc {
            result = result.child(col().w_full().gap(5.0).padding(8.0).radius(7.0).fill(c(CONTROL))
                .child(line("RVC v2".into(), mb(package.archive.size_bytes), false))
                .child(body(s.t(tr::hub_recipe_discover_hint())).wrap()));
        }
        for runtime in &plan.runtimes { result = result.child(line(format!("{:?} {}", runtime.dependency, runtime.version), mb(runtime.bytes), runtime.installed)); }
    } else if busy { result = result.child(recipe_progress(s)); }
    else if let Some(error) = &s.hub.error { result = result.child(label(error, 12.0, 500.0, DANGER).wrap()); }
    result
}
fn confirm(s: &State, confirm: &Confirm, layer: &mut Vec<El>) -> El {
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
        Confirm::VoiceSet(plan) => (
            s.t(tr::hub_voice_sets()),
            format!("{}\n{} · {}\n{}: {} / {}", s.t(tr::hub_voice_set_whole()), plan.identity.id, mb(plan.download_bytes), s.t(tr::hub_installed()), plan.installed_files.len(), plan.installed_files.len() + plan.missing_files.len()),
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
    let recipe = matches!(confirm, Confirm::Package(_));
    let trt = matches!(confirm, Confirm::Runtime(WorkerBackendDependency::TensorRtRtx)) || (recipe && s.hub.recipe_plan.as_ref().is_some_and(|plan| plan.requires_license()));
    let can_confirm = !recipe || (!s.hub.busy() && s.hub.recipe_selection.is_some());
    let mut result = panel()
        .key("hub-confirmation")
        .w_full()
        .padding(14.0)
        .gap(9.0)
        .border(1.0, c(ACCENT_BORDER))
        .child(label(title, 14.0, 650.0, TEXT).wrap())
        .child(if recipe { col().w_full().shrink().min_h(0.0).scroll(ScrollSpec::default()).child(recipe_review(s, layer)) } else { body(details).wrap() });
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
                    .on_press(|s: &mut State| s.hub_cancel_confirmation()),
            )
            .child(
                primary_enabled(
                    "hub-confirm-accept",
                    s.t(if recipe && s.hub.recipe_plan.as_ref().is_some_and(|plan| plan.pending_rvc.is_some()) {
                        tr::hub_recipe_discover()
                    } else if recipe && s.hub.recipe_plan.is_none() {
                        tr::hub_recipe_retry()
                    } else if trt {
                        tr::hub_accept_install()
                    } else {
                        tr::hub_confirm()
                    }),
                    can_confirm,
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
    let mut layer = Vec::new();
    let content = page.child(if s.hub.selected.is_some() {
        detail(s, &mut layer)
    } else {
        catalog(s)
    });
    if let Some(confirmation) = &s.hub.confirmation {
        let mut popups = Vec::new();
        let panel = confirm(s, confirmation, &mut popups).role("dialog").label(s.t(tr::hub_confirm_install())).max_w(720.0).min_h(0.0).shrink().modal(false, |s: &mut State| s.hub_cancel_confirmation());
        layer.push(el().key("hub-confirm-scrim").absolute(0.0, 0.0).w_full().h_full().fill(super::super::settings_kit::form_kit().c.scrim).a11y_hidden());
        layer.push(col().key("hub-confirm-layer").absolute(0.0, 0.0).w_full().h_full().padding(16.0).center().child(panel));
        layer.extend(popups);
    }
    rune_kit::root(content, layer)
}
