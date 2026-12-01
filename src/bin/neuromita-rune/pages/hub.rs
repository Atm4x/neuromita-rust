//! AI Hub is a page in the desktop shell, not a second window.
use super::super::{
    components::{action, button, primary},
    hub_state::{Card, Category, Confirm, Model, Package, Pending, Receipt, RecipeStage, RecipeSession, Key},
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
    Align, El, FileDialogOptions, ScrollSpec, Side, TextEdit, TextStyle, col, el, row, text_input,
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
                    if s.hub.confirmation.is_none() {
                        s.hub.category = category;
                    }
                })
        }))
}
fn card_view(s: &State, card: &Card) -> El {
    let id = if s.hub.cards.iter().filter(|other| other.id == card.id).count() > 1 {
        format!("{}-{}", card.id, card.key.as_ref().map(|key| key.archive_sha256.as_str()).unwrap_or(""))
    } else { card.id.clone() };
    let key = format!("hub-card-{id}");
    let session = card.key.as_ref().and_then(|key| s.hub.recipe_for(key));
    let installed = card.status == SpeechHubResourceState::PackageAndAssets;

    let package = card
        .key
        .as_ref()
        .and_then(|k| s.hub.packages.iter().find(|p| &p.key == k));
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
    if let Some(version) = card.version.as_ref().or_else(|| package.map(|p| &p.version)) {
        title = title.child(label(format!("v{version}"), 11.0, 400.0, SUBTLE));
    }
    if card.update_available { title = title.child(badge(s.t(tr::hub_recipe_new_release()), ICON)); }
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
        .key("hub-card-controls").items_center().gap(6.0).w(220.0).justify_end();
    if let Some(key) = &card.key {
        let active = session.filter(|r| r.stage != RecipeStage::Complete);
        if let Some(recipe) = active {
            let caption = recipe_caption(s, recipe.stage);
            let k = key.clone();
            let is_transfer = recipe.stage.transferring();
            let percent = if is_transfer { recipe_percent(s) } else { None };
            let display = if let Some(p) = percent { format!("{caption} · {p}%") } else { caption.clone() };
            let mut trigger = action(&format!("hub-install-{id}"), &display).w(176.0).h(36.0).px(6.0)
                .border(1.0, c(SETTINGS_FIELD_BORDER))
                .fill(c(if is_transfer { SETTINGS_FIELD } else { ACCENT_SOFT }));
            if is_transfer { trigger = trigger.child(rune_kit::Loader::new().size(13.0).color(c(ICON)).build(&super::super::theme::kit())); }
            controls = controls.child(trigger.child(label(display, 11.0, 600.0, TEXT).truncate()).on_press(move |s: &mut State| s.hub_show_recipe(k.clone())));
            if is_transfer {
                controls = controls.child(action(&format!("hub-cancel-{id}"), &s.t(tr::hub_cancel_download())).size(36.0, 36.0).px(0.0)
                    .fill(c(SETTINGS_BUTTON)).border(1.0,c(SETTINGS_BUTTON_BORDER)).hover_fill(c("#542B3D"))
                    .disabled(recipe.stage == RecipeStage::Cancelling).child(super::super::settings_kit::glyph('\u{f00d}', 14.0, DANGER))
                    .on_press(|s: &mut State| s.hub_request_cancel_recipe()));
            } else {
                let k = key.clone();
                controls = controls.child(info_button(s, &format!("hub-open-{id}"), k));
            }
        } else if installed {
            let k = key.clone();
            let update = s.hub.cards.iter().find(|other| other.id == card.id && other.update_available).and_then(|other| other.key.clone());
            let mut status = row().w(176.0).h(36.0).center().gap(6.0)
                .child(el().size(22.0,22.0).radius(11.0).fill(c("#203A30")).center().child(s.assets.icon("check", 12.0, SUCCESS)))
                .child(label(s.t(tr::hub_installed()), 12.0, 550.0, MUTED).truncate());
            if let Some(target) = update {
                status = status.child(action(&format!("hub-update-{id}"), &s.t(tr::hub_recipe_new_release())).size(30.0,30.0).px(0.0)
                    .border(1.0, c(ACCENT_BORDER)).child(s.assets.icon("refresh", 14.0, ICON))
                    .on_press(move |s: &mut State| s.hub_show_recipe(target.clone())));
            }
            controls = controls.child(status);
            controls = controls.child(action(&format!("hub-open-{id}"), &s.t(tr::hub_open()))
                .size(36.0, 36.0).px(0.0).disabled(s.hub.locked())
                .child(s.assets.icon("settings", 16.0, ICON))
                .on_press_tx(move |s: &mut State, tx| { s.hub_open(k.clone()); tx.instant(); }));
        } else {
            let k = key.clone();
            let prepared = card.status == SpeechHubResourceState::PackageOnly;
            let caption = s.t(if prepared { tr::hub_recipe_resources() } else if card.update_available { tr::hub_recipe_update() } else { tr::hub_install() });
            controls = controls.child(primary(&format!("hub-install-{id}"), caption)
                .w(176.0).h(36.0).disabled(s.hub.locked())
                .on_press(move |s: &mut State| {
                    if prepared { s.hub_open_recipe(k.clone()); } else { s.hub_start_recipe(k.clone()); }
                }));
            controls = controls.child(info_button(s, &format!("hub-open-{id}"), key.clone()));
        }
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
    panel().key(key).w_full().h(70.0).padding(10.0)
        .child(row().h(48.0).items_center().gap(12.0)
            .child(el().size(44.0, 44.0).radius(10.0).fill(c(ACCENT_SOFT)).center()
                .child(s.assets.icon(category_icon(&card.category), 23.0, ICON)))
            .child(info).child(metadata).child(controls))
}
fn info_button(s: &State, id: &str, key: Key) -> El {
    action(id, &s.t(tr::hub_recipe_info())).size(36.0, 36.0).px(0.0)
        .child(super::super::settings_kit::glyph('\u{f05a}', 16.0, ICON))
        .on_press(move |s: &mut State| s.hub_show_recipe(key.clone()))
}
fn recipe_percent(s: &State) -> Option<i32> {
    s.hub.download.as_ref().filter(|(_, p, active)| *active && *p >= 0).map(|(_, p, _)| *p)
}
fn recipe_caption(s: &State, stage: RecipeStage) -> String {
    s.t(match stage {
        RecipeStage::Preparing => tr::hub_recipe_preparing_short(),
        RecipeStage::Review => tr::hub_recipe_resources(),
        RecipeStage::Discovering => tr::hub_recipe_discover_short(),
        RecipeStage::Installing => tr::hub_recipe_installing(),
        RecipeStage::Cancelling => tr::hub_recipe_cancelling(),
        RecipeStage::Complete => tr::hub_installed(),
        RecipeStage::Failed => tr::hub_recipe_failed(),
        RecipeStage::Cancelled => tr::hub_recipe_cancelled(),
    })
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
    let progress = recipe_percent(s);
    let result = col().w_full().gap(8.0)
        .child(row().items_center().gap(8.0)
            .child(rune_kit::Loader::new().size(17.0).color(c(ICON)).build(&super::super::theme::kit()))
            .child(label(s.hub.download.as_ref().filter(|d| d.2).map(|d| d.0.clone()).unwrap_or_else(|| s.t(tr::hub_working())), 12.0, 500.0, MUTED).grow(1.0).wrap())
            .children(progress.map(|p| label(format!("{p}%"), 14.0, 650.0, TEXT))))
        .child(rune_kit::Progress::new(progress.map(|p| p as f32 / 100.0)).build(&super::super::theme::kit()));
    result
}
fn recipe_check(checked: bool) -> El {
    el().size(17.0,17.0).radius(4.0).center()
        .fill(c(if checked { ACCENT } else { SETTINGS_FIELD }))
        .border(1.0,c(if checked { ACCENT_HOVER } else { MUTED }))
        .children(checked.then(|| super::super::settings_kit::glyph('\u{f00c}',10.0,TEXT)))
}
fn recipe_review(s: &State, recipe: &RecipeSession, layer: &mut Vec<El>) -> El {
    let Some(selection) = &recipe.selection else { return body(s.t(tr::hub_issue())); };
    let Some(package) = s.hub.packages.iter().find(|p| p.key.package_id == selection.package_id && p.key.archive_sha256 == selection.archive_sha256) else { return body(s.t(tr::hub_issue())); };
    let busy = s.hub.busy();
    let enabled = !busy && selection.package_id != "rvc-v2";
    let count = selection.model_ids.len();
    let caption = match count {
        0 => s.t(tr::hub_recipe_no_models()),
        1 => package.models.iter().find(|m| selection.model_ids.contains(&m.id)).map(|m| m.title.clone()).unwrap_or_default(),
        _ => format!("{}: {count}", s.t(tr::hub_recipe_selected())),
    };
    let trigger = row().key("hub-recipe-model-trigger").role("button").label(&caption).expanded(recipe.model_menu).focusable(enabled).disabled(!enabled)
        .w_full().min_w(0.0).h(34.0).radius(8.0).px(10.0).gap(8.0).items_center()
        .fill(c(SETTINGS_FIELD)).border(1.0,c(SETTINGS_FIELD_BORDER)).hover_fill(c(SETTINGS_BUTTON_HOVER))
        .child(label(caption,13.0,550.0,TEXT).grow(1.0).min_w(0.0).truncate())
        .child(super::super::settings_kit::glyph('\u{f078}',10.0,MUTED))
        .on_press(|s: &mut State| {
            if s.hub.busy() { return; }
            if s.hub.recipe.as_ref().is_some_and(|r| r.model_menu) { s.hub_finish_recipe_models(); }
            else if let Some(r) = &mut s.hub.recipe { r.model_menu = true; }
        });
    if recipe.model_menu {
        let list = col().w_full().gap(2.0).children(package.models.iter().map(|model| {
            let checked = selection.model_ids.contains(&model.id);
            let enabled = !model.artifacts.iter().any(|(_, required)| *required);
            let id = model.id.clone();
            row().key(format!("hub-recipe-models-option-{id}")).role("checkbox").label(&model.title).checked(checked).focusable(enabled).disabled(!enabled)
                .w_full().h(34.0).gap(8.0).px(8.0).items_center().radius(6.0)
                .fill(c(if checked { ACCENT_SOFT } else { TRANSPARENT })).hover_fill(c(SETTINGS_BUTTON_HOVER))
                .child(label(&model.title,12.0,if checked {650.0} else {500.0},if checked {TEXT} else {MUTED}).grow(1.0).min_w(0.0).truncate())
                .child(recipe_check(checked))
                .on_press(move |s: &mut State| s.hub_toggle_recipe_model(&id))
        }));
        layer.push(col().key("hub-recipe-model-menu").role("dialog").label(s.t(tr::hub_models()))
            .w(420.0).max_h(280.0).padding(5.0).radius(10.0).fill(c(PANEL)).border(1.0,c(BORDER)).shadow(5.0,20.0,c("#00000066"))
            .child(col().w_full().shrink().min_h(0.0).scroll(ScrollSpec::default()).child(list))
            .focus_return("hub-recipe-model-trigger").modal(true,State::hub_finish_recipe_models)
            .anchored_fit("hub-recipe-model-trigger",Side::Bottom,Align::Center,5.0));
    }
    let mut result = col().w_full().gap(12.0)
        .child(col().gap(5.0).child(label(s.t(tr::hub_models()),12.0,550.0,MUTED)).child(trigger));
    if matches!(selection.package_id.as_str(), "silero-tts" | "f5-tts" | "fish-speech-1.5" | "omnivoice") {
        let title = s.t(if selection.package_id == "silero-tts" { tr::hub_recipe_rvc() } else { tr::hub_recipe_rvc_optional() });
        result = result.child(row().key("hub-recipe-rvc").role("checkbox").label(&title).checked(selection.include_rvc).focusable(!busy).disabled(busy).items_center().gap(8.0).h(30.0).radius(6.0).hover_fill(c(SETTINGS_BUTTON_HOVER))
            .child(recipe_check(selection.include_rvc)).child(label(title,13.0,500.0,TEXT).wrap()).on_press(|s: &mut State| s.hub_toggle_recipe_rvc()));
    }
    if let Some(plan) = &recipe.plan {
        let line = |title: String, size: String, installed: bool| {
            row().w_full().min_h(23.0).items_center().gap(8.0).child(label(title,12.0,500.0,TEXT).grow(1.0).wrap())
                .child(label(if installed { s.t(tr::hub_installed()) } else { size },11.0,450.0,MUTED))
        };
        result = result.child(divider());
        for entry in &plan.entries {
            let title = format!("{} {}", worker_label(&entry.package.package_id).0, entry.package.package_version);
            let mut branch = col().w_full().gap(3.0).child(line(title, if entry.archive_cached { s.t(tr::hub_recipe_cached()) } else { mb(entry.package.archive.size_bytes) }, entry.installed));
            for model in &entry.models { branch = branch.child(row().px(14.0).gap(8.0).items_center().child(el().w(9.0).h(1.0).fill(c(BORDER))).child(line(model.title.clone(), mb(model.bytes), model.installed).grow(1.0))); }
            result = result.child(branch);
        }
        if let Some(package) = &plan.pending_rvc {
            result = result.child(col().w_full().gap(3.0).child(line("RVC v2".into(), mb(package.archive.size_bytes), false))
                .child(label(s.t(tr::hub_recipe_discover_hint()),11.0,400.0,MUTED).wrap()));
        }
        for runtime in &plan.runtimes { result = result.child(line(format!("{:?} {}", runtime.dependency, runtime.version), mb(runtime.bytes), runtime.installed)); }
        result = result.child(divider()).child(row().items_center().child(label(s.t(tr::hub_weights_size()),12.0,500.0,MUTED).grow(1.0)).child(label(format!("{}{}",mb(plan.download_bytes()),if plan.pending_rvc.is_some(){"+"}else{""}),15.0,650.0,TEXT)));
    } else if busy { result = result.child(recipe_progress(s)); }
    else if let Some(error) = &recipe.error { result = result.child(label(error,12.0,500.0,DANGER).wrap()); }
    result
}
fn danger_button(key: &str, title: String, filled: bool) -> El {
    action(key,&title).fill(c(if filled { "#713345" } else { TRANSPARENT })).border(1.0,c(TRANSPARENT)).hover_fill(c("#542B3D"))
        .child(label(title,13.0,600.0,if filled { TEXT } else { DANGER }).align(Align::Center).align_y(Align::Center))
}
fn recipe_dialog(s: &State, key: &Key, layer: &mut Vec<El>) -> El {
    let recipe = s.hub.recipe_for(key);
    let stage = recipe.map(|r| r.stage);
    let card = s.hub.cards.iter().find(|card| card.key.as_ref() == Some(key));
    let title = card.map(|c| c.title.clone()).unwrap_or_else(|| worker_label(&key.package_id).0.into());
    let heading_text = stage.map(|stage| recipe_caption(s, stage)).unwrap_or_else(|| s.t(tr::hub_recipe_info()));
    let mut content = col().w_full().gap(12.0);
    match (stage, recipe) {
        (None, _) => {
            content = content.child(body(card.map(|card| description(s, card)).unwrap_or_else(|| worker_label(&key.package_id).1.into())).wrap())
                .child(body(s.t(tr::hub_recipe_info_hint())).wrap());
            if let Some(card) = card {
                let details = [card.version.as_ref().map(|v| format!("v{v}")), card.bytes.map(mb)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                if !details.is_empty() { content = content.child(label(details, 13.0, 550.0, MUTED)); }
            }
        }
        (Some(RecipeStage::Review), Some(recipe)) => { content = content.child(recipe_review(s, recipe, layer)); }
        (Some(RecipeStage::Complete), _) => {
            content = content.child(col().w_full().items_center().py(14.0).gap(12.0)
                .child(el().size(64.0,64.0).radius(32.0).fill(c("#203A30")).center().child(s.assets.icon("check",30.0,SUCCESS)))
                .child(label(s.t(tr::hub_installed()),21.0,650.0,TEXT).align(Align::Center)));
        }
        (Some(RecipeStage::Failed | RecipeStage::Cancelled), Some(recipe)) => {
            content = content.child(label(heading_text.clone(), 18.0, 650.0, if stage == Some(RecipeStage::Failed) { DANGER } else { MUTED }));
            if let Some(error) = &recipe.error { content = content.child(body(error).wrap()); }
            content = content.child(body(s.t(tr::hub_recipe_resume_hint())).wrap());
        }
        (Some(_), _) => { content = content.child(label(heading_text.clone(),15.0,600.0,TEXT)).child(recipe_progress(s)).child(label(s.t(tr::hub_recipe_background_hint()),12.0,400.0,MUTED).wrap()); }
    }
    let trt = recipe.and_then(|r| r.plan.as_ref()).is_some_and(|plan| plan.requires_license()) && stage == Some(RecipeStage::Review);
    if trt { content = content.child(button("hub-runtime-license", s.t(tr::hub_license())).on_press_tx(|_: &mut State, tx| { let _ = tx.open_url(TENSORRT_LICENSE_URL); })); }
    let mut footer = row().justify_end().items_center().gap(8.0);
    if stage != Some(RecipeStage::Review) {
        footer = footer.child(super::super::settings_kit::button("hub-confirm-cancel", s.t(tr::hub_recipe_close()),None,false).on_press(|s: &mut State| s.hub_cancel_confirmation()));
    }
    if stage.is_some_and(RecipeStage::transferring) {
        footer = footer.child(danger_button("hub-recipe-cancel-operation", s.t(tr::hub_recipe_cancel_action()),false).disabled(stage == Some(RecipeStage::Cancelling)).on_press(|s: &mut State| s.hub_request_cancel_recipe()));
    } else if stage == Some(RecipeStage::Review) {
        let can_confirm = !s.hub.busy() && recipe.is_some_and(|r| !r.model_menu && r.selection.as_ref().is_some_and(|selection| !selection.model_ids.is_empty()));
        if s.hub.packages.iter().find(|p| &p.key == key).is_some_and(|p| p.models.iter().any(|m| m.artifacts.iter().any(|(_, required)| *required))) {
            let key = key.clone();
            footer = footer.child(button("hub-recipe-manual", s.t(tr::hub_recipe_manual())).disabled(s.hub.busy()).on_press(move |s: &mut State| {
                s.hub_defer_recipe();
                s.hub_open(key.clone());
            }));
        }
        footer = footer.child(super::super::settings_kit::button("hub-recipe-defer", s.t(tr::hub_recipe_later()),None,false).disabled(s.hub.busy()).on_press(|s: &mut State| s.hub_defer_recipe()));
        let text = if recipe.and_then(|r| r.plan.as_ref()).is_some_and(|p| p.pending_rvc.is_some()) { tr::hub_recipe_discover() }
            else if recipe.is_some_and(|r| r.plan.is_none()) { tr::hub_recipe_retry() }
            else if trt { tr::hub_accept_install() } else { tr::hub_recipe_install_selected() };
        footer = footer.child(super::super::settings_kit::button_enabled("hub-confirm-accept", s.t(text),None,true,can_confirm).on_press(|s: &mut State| s.hub_confirm()));
    } else if stage != Some(RecipeStage::Complete) {
        footer = footer.child(super::super::settings_kit::button_enabled("hub-confirm-accept", s.t(tr::hub_install()),None,true,!s.hub.busy() && !s.hub.recipe_reserved()).on_press(|s: &mut State| s.hub_confirm()));
    }
    let subtitle = if stage == Some(RecipeStage::Review) { format!("{} · {}",title,s.t(tr::hub_confirm_install())) } else { title };
    panel().key("hub-confirmation").w_full().padding(20.0).gap(14.0).shadow(8.0,24.0,c("#00000066"))
        .child(row().items_center().gap(9.0).child(label(subtitle, 19.0, 650.0, TEXT).grow(1.0).truncate())
            .child(action("hub-recipe-close", &s.t(tr::hub_recipe_close())).size(28.0,28.0).px(0.0).fill(c(TRANSPARENT)).border(1.0,c(TRANSPARENT)).child(super::super::settings_kit::glyph('\u{f00d}',12.0,MUTED)).on_press(|s: &mut State| s.hub_cancel_confirmation())))
        .child(col().w_full().shrink().min_h(0.0).scroll(ScrollSpec::default()).child(content)).child(footer)
}
fn confirm(s: &State, confirm: &Confirm, layer: &mut Vec<El>) -> El {
    let (title, details) = match confirm {
        Confirm::Package(key) => return recipe_dialog(s, key, layer),
        Confirm::CancelRecipe { key, .. } => {
            let active = s.hub.recipe_for(key).is_some_and(|r| r.stage.transferring() && r.stage != RecipeStage::Cancelling);
            return panel().key("hub-confirmation").w_full().padding(20.0).gap(12.0)
                .child(label(s.t(tr::hub_recipe_cancel_question()),19.0,650.0,TEXT))
                .child(body(s.t(tr::hub_recipe_cancel_warning())).wrap())
                .child(row().justify_end().gap(8.0)
                    .child(button("hub-cancel-keep",s.t(tr::hub_recipe_keep())).on_press(|s: &mut State| s.hub_cancel_confirmation()))
                    .child(danger_button("hub-cancel-confirm",s.t(tr::hub_recipe_cancel_action()),true).disabled(!active).on_press(|s: &mut State| s.hub_confirm())));
        }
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
    let trt = matches!(confirm, Confirm::Runtime(WorkerBackendDependency::TensorRtRtx));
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
                    .on_press(|s: &mut State| s.hub_cancel_confirmation()),
            )
            .child(
                primary_enabled(
                    "hub-confirm-accept",
                    s.t(if trt { tr::hub_accept_install() } else { tr::hub_confirm() }),
                    true,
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
    if s.hub.pending.is_some() && !s.hub.recipe_reserved() {
        page = page.child(label(s.t(tr::hub_working()), 12.0, 500.0, MUTED));
    }
    if let Some((summary, percent, true)) = &s.hub.download && !s.hub.recipe_reserved() {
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
    if let Some(recipe) = s.hub.recipe.as_ref().filter(|r| !r.stage.terminal()) {
        let visible = s.hub.selected.is_none() && s.hub.cards.iter().any(|card| card.key.as_ref() == Some(&recipe.key) && s.hub.filter(card));
        if !visible {
            let key = recipe.key.clone();
            page = page.child(panel().padding(9.0).child(row().items_center().gap(9.0)
                .children(recipe.stage.transferring().then(|| rune_kit::Loader::new().size(16.0).build(&super::super::theme::kit())))
                .child(label(format!("{} · {}", worker_label(&key.package_id).0, recipe_caption(s, recipe.stage)), 13.0, 600.0, TEXT).grow(1.0).truncate())
                .child(button("hub-session-open", s.t(tr::hub_recipe_info())).on_press(move |s: &mut State| s.hub_show_recipe(key.clone())))
                .children(recipe.stage.transferring().then(|| danger_button("hub-session-cancel", s.t(tr::hub_recipe_cancel_action()),false).disabled(recipe.stage == RecipeStage::Cancelling).on_press(|s: &mut State| s.hub_request_cancel_recipe())))));
        }
    }
    let mut layer = Vec::new();
    let content = page.child(if s.hub.selected.is_some() {
        detail(s, &mut layer)
    } else {
        catalog(s)
    });
    if let Some(confirmation) = &s.hub.confirmation {
        let mut popups = Vec::new();
        let panel = confirm(s, confirmation, &mut popups).role("dialog").label(s.t(tr::hub_confirm_install())).max_w(if matches!(confirmation, Confirm::Package(_) | Confirm::CancelRecipe { .. }) { 510.0 } else { 720.0 }).min_h(0.0).shrink().modal(false, |s: &mut State| s.hub_cancel_confirmation());
        layer.push(el().key("hub-confirm-scrim").absolute(0.0, 0.0).w_full().h_full().fill(super::super::settings_kit::form_kit().c.scrim).a11y_hidden());
        layer.push(col().key("hub-confirm-layer").absolute(0.0, 0.0).w_full().h_full().padding(16.0).center().child(panel));
        layer.extend(popups);
    }
    rune_kit::root(content, layer)
}
