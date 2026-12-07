//! Character settings workspace: PyQt library, splitter and detail sections.
use super::super::{characters_state::Choice, settings_kit as sk, state::State, strings, theme::*};
use crate::desktop_common::runtime::Command;
use neuromita::{
    character::{CharacterId, character_definition},
    localization::i18n,
    settings::PresetSelection,
    timeline::domain::MessageRole,
};
use rune::{Cursor, El, Phase, ScrollSpec, TextStyle, col, el, row};
use rune_kit::{Dialog, Menu, MenuItem, TextInput};

fn tr(s: &State, id: &str, source: &str) -> String {
    s.t(i18n(id, source))
}
fn portrait(s: &State, id: CharacterId, size: f32) -> El {
    s.assets.portrait(id, size).unwrap_or_else(|| {
        el().size(size, size)
            .radius(size / 2.0)
            .fill(c(SETTINGS_HEADING_BG))
            .center()
            .child(sk::glyph('\u{f007}', size * 0.48, MUTED))
    })
}
fn editable(s: &State) -> bool {
    s.characters_ui.ready() && !s.characters_ui.pending() && (s.preview || s.characters_live())
}
fn library(s: &State, width: f32) -> El {
    let ui = &s.characters_ui;
    let query = ui.search.text.trim().to_lowercase();
    let search = tr(s, "settings.characters.search", "Поиск персонажей…");
    let cards = col()
        .w_full()
        .gap(6.0)
        .children(CharacterId::ALL.into_iter().filter_map(|id| {
            let name = s.t(character_definition(id).name);
            if !query.is_empty()
                && !name.to_lowercase().contains(&query)
                && !id.as_str().to_lowercase().contains(&query)
            {
                return None;
            }
            let current = ui.selected == id;
            let active = s.selection.is_some_and(|v| v.character == id);
            Some(
                row()
                    .key(format!("characters-select-{}", id.as_str()))
                    .role("radio")
                    .label(&name)
                    .checked(current)
                    .focusable(!ui.pending())
                    .disabled(ui.pending())
                    .w_full()
                    .h(48.0)
                    .radius(9.0)
                    .border(
                        1.0,
                        c(if current {
                            MUTED
                        } else {
                            SETTINGS_FIELD_BORDER
                        }),
                    )
                    .fill(c(SETTINGS_PANEL))
                    .hover_fill(c(SETTINGS_BUTTON_HOVER))
                    .px(8.0)
                    .gap(8.0)
                    .items_center()
                    .child(portrait(s, id, 32.0))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(label(name, 12.0, 700.0, TEXT).truncate())
                            .child(label(format!("id: {id}"), 11.0, 400.0, MUTED).truncate()),
                    )
                    .children(active.then(|| {
                        el().size(8.0, 8.0).radius(4.0).fill(c(SUCCESS)).help(tr(
                            s,
                            "settings.characters.active-chat",
                            "Активна в чате",
                        ))
                    }))
                    .on_press(move |s: &mut State| s.character_select(id)),
            )
        }));
    col()
        .key("characters-library")
        .w(width)
        .h_full()
        .min_h(0.0)
        .radius(12.0)
        .fill(c(SETTINGS_PANEL))
        .border(1.0, c(SETTINGS_BORDER))
        .padding(10.0)
        .gap(6.0)
        .child(
            row()
                .w_full()
                .items_center()
                .h(20.0)
                .child(
                    label(
                        tr(s, "settings.characters.library", "Библиотека персонажей"),
                        14.0,
                        600.0,
                        TEXT,
                    )
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
                )
                .child(sk::hint(CharacterId::ALL.len().to_string())),
        )
        .child(
            TextInput::new(&ui.search)
                .label(search.clone())
                .placeholder(search)
                .width(None)
                .height(38.0)
                .text_style(TextStyle::new(12.0, 400.0))
                .leading_icon(&rune_kit::glyphs::SEARCH)
                .on_edit(|s: &mut State| &mut s.characters_ui.search)
                .build(&sk::form_kit())
                .key("characters-search"),
        )
        .child(
            col()
                .key("characters-list")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .radius(10.0)
                .fill(c(SETTINGS_FIELD))
                .border(1.0, c(SETTINGS_FIELD_BORDER))
                .padding(6.0)
                .scroll(ScrollSpec::default())
                .child(cards),
        )
}
fn info(title: String, value: &str) -> El {
    row()
        .w_full()
        .items_start()
        .gap(8.0)
        .child(label(title, 12.0, 600.0, TEXT))
        .child(
            sk::ink(if value.is_empty() { "—" } else { value })
                .grow(1.0)
                .min_w(0.0)
                .wrap(),
        )
}
fn trigger(
    s: &State,
    choice: Choice,
    key: &str,
    title: String,
    value: String,
    enabled: bool,
) -> El {
    sk::field_trigger(s, key, value, None)
        .h(40.0)
        .role("combobox")
        .label(title)
        .focusable(enabled)
        .disabled(!enabled)
        .on_press(move |s: &mut State| {
            s.characters_ui.menu = (s.characters_ui.menu != Some(choice)).then_some(choice)
        })
}
fn prompt(s: &State, layer: &mut Vec<El>) -> El {
    let ui = &s.characters_ui;
    let info_set = ui.effective_prompt();
    let available = ui.available_sets().count() > 0;
    let title = tr(s, "settings.characters.prompt-set", "Набор промптов");
    let value = info_set
        .map(|p| p.name.clone())
        .or_else(|| ui.draft.prompt_set.clone())
        .unwrap_or_else(|| {
            tr(
                s,
                "settings.characters.prompt-empty",
                "Наборы промптов не найдены",
            )
        });
    let mut menu = Menu::new("characters-prompt")
        .trigger(trigger(
            s,
            Choice::Prompt,
            "characters-prompt-value",
            title.clone(),
            value,
            editable(s) && available,
        ))
        .min_width(240.0)
        .open(ui.menu == Some(Choice::Prompt))
        .on_close(|s: &mut State| s.characters_ui.menu = None);
    for (i, p) in ui.available_sets().enumerate() {
        let name = p.name.clone();
        menu = menu.item(
            MenuItem::new(name.clone())
                .key(format!("characters-prompt-option-{i}"))
                .checked(info_set.is_some_and(|set| set.name == name))
                .on_select(move |s: &mut State| s.characters_ui.choose_prompt(name.clone())),
        );
    }
    let mut body = col()
        .w_full()
        .gap(8.0)
        .child(menu.build(&sk::form_kit(), layer));
    if let Some(p) = info_set {
        body = body
            .child(info(
                tr(s, "settings.characters.author", "Автор:"),
                &p.author,
            ))
            .child(info(
                tr(s, "settings.characters.version", "Версия:"),
                &p.version,
            ))
            .child(label(
                tr(s, "settings.characters.prompt-description", "Описание:"),
                12.0,
                600.0,
                TEXT,
            ))
            .child(
                sk::ink(if p.description.is_empty() {
                    "—"
                } else {
                    &p.description
                })
                .wrap(),
            );
    } else if ui.draft.prompt_set.is_some() {
        body = body.child(
            label(
                s.t(strings::characters_prompt_missing()),
                12.0,
                400.0,
                DANGER,
            )
            .wrap(),
        );
    }
    body = body.child(
        row()
            .w_full()
            .gap(6.0)
            .child(
                sk::button_enabled(
                    "characters-open-prompt",
                    tr(
                        s,
                        "settings.characters.open-prompt-folder",
                        "Открыть папку набора",
                    ),
                    Some('\u{f07c}'),
                    false,
                    s.characters_live() && info_set.is_some() && !ui.dirty() && !ui.pending(),
                )
                .grow(1.0)
                .min_w(0.0)
                .h(34.0)
                .on_press(|s: &mut State| {
                    s.dispatch(Command::OpenPromptFolder(s.characters_ui.selected));
                }),
            )
            .child(
                sk::button_enabled(
                    "characters-reload",
                    tr(s, "settings.characters.reload", "Перезагрузить"),
                    Some('\u{f021}'),
                    false,
                    s.characters_live(),
                )
                .grow(1.0)
                .min_w(0.0)
                .h(34.0)
                .on_press(|s: &mut State| {
                    s.dispatch(Command::RefreshPromptCatalog);
                }),
            ),
    );
    sk::collapsible(s, "characters-prompt", title, None, '\u{f15c}', true, body)
}
fn preset_text(s: &State, value: PresetSelection) -> String {
    let catalog = s.api_ui.catalog.as_ref();
    match value {
        PresetSelection::Active => {
            let active = s
                .settings
                .as_ref()
                .map(|settings| settings.values.presets.active);
            let name = catalog
                .and_then(|c| c.records.iter().find(|p| Some(p.id) == active))
                .map(|p| p.name.as_str());
            let title = tr(s, "settings.preset.active", "Активный пресет");
            if let Some(name) = name {
                format!("{title} · {name}")
            } else {
                title
            }
        }
        PresetSelection::Specific(id) => catalog
            .and_then(|c| c.records.iter().find(|p| p.id == id))
            .map(|p| p.name.clone())
            .unwrap_or_else(|| {
                format!(
                    "#{} · {}",
                    id.0,
                    tr(s, "settings.preset.provider-missing", "Провайдер не выбран")
                )
            }),
    }
}
fn preset(s: &State, choice: Choice, title: String, layer: &mut Vec<El>) -> El {
    let ui = &s.characters_ui;
    let selected = ui.selection(choice);
    let key = match choice {
        Choice::Common => "characters-common",
        Choice::Reply => "characters-reply",
        Choice::React => "characters-react",
        Choice::Initiate => "characters-initiate",
        _ => unreachable!(),
    };
    let mut menu = Menu::new(key)
        .trigger(trigger(
            s,
            choice,
            &format!("{key}-value"),
            title.clone(),
            preset_text(s, selected),
            editable(s),
        ))
        .min_width(240.0)
        .open(ui.menu == Some(choice))
        .on_close(|s: &mut State| s.characters_ui.menu = None)
        .item(
            MenuItem::new(tr(s, "settings.preset.active", "Активный пресет"))
                .key(format!("{key}-active"))
                .checked(selected == PresetSelection::Active)
                .on_select(move |s: &mut State| {
                    s.characters_ui
                        .choose_preset(choice, PresetSelection::Active)
                }),
        );
    if let Some(catalog) = &s.api_ui.catalog {
        for p in &catalog.records {
            let value = PresetSelection::Specific(p.id);
            let id = p.id;
            let name = if p.configured {
                p.name.clone()
            } else {
                format!(
                    "{} · {}",
                    p.name,
                    tr(s, "settings.preset.provider-missing", "Провайдер не выбран")
                )
            };
            menu = menu.item(
                MenuItem::new(name)
                    .key(format!("{key}-{}", id.0))
                    .checked(value == selected)
                    .disabled(!p.configured)
                    .on_select(move |s: &mut State| s.characters_ui.choose_preset(choice, value)),
            );
        }
    }
    col()
        .w_full()
        .gap(6.0)
        .child(sk::ink(title).wrap())
        .child(menu.build(&sk::form_kit(), layer))
}
fn provider(s: &State, layer: &mut Vec<El>) -> El {
    let on = s.characters_ui.split;
    let enabled = editable(s);
    let title = tr(
        s,
        "settings.characters.split-presets",
        "Отдельные пресеты для разных видов генерации",
    );
    let mut body = col()
        .w_full()
        .gap(10.0)
        .child(sk::hint(tr(
            s,
            "settings.characters.provider-note",
            "Провайдер задаётся выбранным пресетом генерации.",
        )))
        .child(
            row()
                .key("characters-split")
                .role("checkbox")
                .label(&title)
                .checked(on)
                .disabled(!enabled)
                .focusable(enabled)
                .items_center()
                .gap(8.0)
                .child(
                    el().size(18.0, 18.0)
                        .radius(4.0)
                        .border(1.0, c(SETTINGS_FIELD_BORDER))
                        .fill(c(if on && enabled {
                            ACCENT
                        } else {
                            SETTINGS_FIELD
                        }))
                        .center()
                        .children(on.then(|| {
                            sk::glyph('\u{f00c}', 11.0, if enabled { TEXT } else { MUTED })
                        })),
                )
                .child(sk::ink(title).wrap().grow(1.0).min_w(0.0))
                .on_press(|s: &mut State| s.characters_ui.toggle_split()),
        );
    if on {
        for (choice, key, source) in [
            (
                Choice::Reply,
                "settings.operation.reply",
                "Ответ на сообщение",
            ),
            (
                Choice::React,
                "settings.operation.react",
                "Реакция на событие",
            ),
            (
                Choice::Initiate,
                "settings.operation.initiate",
                "Инициатива",
            ),
        ] {
            body = body.child(preset(s, choice, tr(s, key, source), layer));
        }
    } else {
        body = body.child(preset(
            s,
            Choice::Common,
            tr(
                s,
                "settings.characters.generation-preset",
                "Пресет генерации",
            ),
            layer,
        ));
    }
    sk::collapsible(
        s,
        "characters-provider",
        tr(s, "settings.characters.provider", "Провайдер для персонажа"),
        None,
        '\u{f1e6}',
        false,
        body,
    )
}
fn debug(s: &State) -> El {
    let mut body = col().w_full().gap(6.0);
    match &s.characters_ui.debug {
        Some((id, fields, error)) if *id == s.characters_ui.selected => {
            if let Some(error) = error {
                body = body.child(label(error, 12.0, 400.0, DANGER).wrap());
            } else if fields.is_empty() {
                body = body.child(sk::hint(tr(
                    s,
                    "settings.characters.debug-empty",
                    "Нет переменных для отображения",
                )));
            } else {
                for field in fields {
                    body = body.child(info(field.label.clone(), &field.value));
                }
            }
        }
        _ => {
            body = body.child(sk::hint(tr(
                s,
                "settings.characters.debug-loading",
                "Получение переменных…",
            )))
        }
    }
    sk::collapsible(
        s,
        "characters-debug",
        tr(
            s,
            "settings.characters.debug-values",
            "Переменные персонажа",
        ),
        None,
        '\u{f121}',
        false,
        body,
    )
}
fn history(s: &State) -> El {
    let title = s.t(strings::characters_history_open());
    sk::collapsible(
        s,
        "characters-history",
        tr(
            s,
            "settings.characters.history",
            "История персонажа и память",
        ),
        None,
        '\u{f1da}',
        false,
        col()
            .w_full()
            .gap(8.0)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(14.0)
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(3.0)
                            .child(sk::ink(title.clone()))
                            .child(sk::hint(s.t(strings::characters_history_note()))),
                    )
                    .child(
                        sk::button_enabled(
                            "characters-history-open",
                            title,
                            Some('\u{f0ce}'),
                            false,
                            s.characters_live(),
                        )
                        .w(180.0)
                        .h(34.0)
                        .on_press(|s: &mut State| s.character_history(0, true)),
                    ),
            )
            .child(super::super::character_memory::entry(s))
            .child(super::super::character_inspector::entry(s))
            .child(sk::hint(s.t(strings::characters_history_pending()))),
    )
}
fn history_dialog(s: &State, layer: &mut Vec<El>) {
    let Some(history) = &s.characters_ui.history else {
        return;
    };
    let busy = history.pending.is_some();
    let browse = !busy && history.actions.browse();
    let mut content = col().w_full().gap(10.0).padding(16.0).child(super::super::character_inspector::tabs(s, super::super::character_inspector::Tab::History, browse));
    let feedback = history.error.as_ref().map(|error| (error.clone(), DANGER))
        .or_else(|| busy.then(|| (s.t(strings::characters_history_loading()), MUTED)));
    content = content.child(sk::operation_feedback("characters-history-feedback", feedback));
    if let Some(page) = &history.page {
        let messages = &page.messages;
        let start = page.total.saturating_sub(page.offset + messages.len());
        let end = page.total.saturating_sub(page.offset);
        content = content.child(sk::hint(format!(
            "{}–{} / {}",
            if messages.is_empty() { 0 } else { start + 1 },
            end,
            page.total
        )));
        let mut rows = col().w_full().gap(0.0);
        if messages.is_empty() {
            rows = rows.child(sk::hint(s.t(strings::characters_history_empty())));
        }
        for (i, m) in messages.iter().enumerate() {
            let role = match m.role {
                MessageRole::User => s.t(strings::characters_history_user()),
                MessageRole::Assistant => s.t(strings::characters_history_assistant()),
                MessageRole::System => s.t(strings::characters_history_system()),
            };
            let id=m.event_id;
            rows = rows.child(
                row()
                    .key(format!("characters-history-message-{}", m.event_id.0))
                    .w_full()
                    .min_h(34.0)
                    .px(8.0)
                    .py(7.0)
                    .gap(10.0)
                    .items_start()
                    .role("button").label(&m.content).focusable(browse).disabled(!browse)
                    .fill(c(if history.actions.selected(id) { ACCENT_SOFT } else if i % 2 == 0 {
                        SETTINGS_FIELD
                    } else {
                        SETTINGS_PANEL
                    }))
                    .child(
                        label(m.sequence.to_string(), 11.0, 400.0, MUTED)
                            .w(55.0)
                            .truncate(),
                    )
                    .child(
                        label(m.speaker.clone().unwrap_or(role), 12.0, 600.0, TEXT)
                            .w(112.0)
                            .wrap(),
                    )
                    .child(sk::ink(&m.content).grow(1.0).min_w(0.0).wrap())
                    .on_press(move|s:&mut State|s.character_history_select(id)),
            );
        }
        content = content.child(
            col()
                .key("characters-history-list")
                .w_full()
                .h(340.0)
                .min_h(0.0)
                .shrink()
                .radius(8.0)
                .border(1.0, c(SETTINGS_BORDER))
                .scroll(ScrollSpec::default())
                .child(rows),
        );
        let older = page.offset.saturating_add(messages.len());
        let newer = page.offset.saturating_sub(200);
        content = content.child(
            row()
                .gap(8.0)
                .child(
                    sk::button_enabled(
                        "characters-history-older",
                        s.t(strings::characters_history_older()),
                        Some('\u{f053}'),
                        false,
                        browse && older < page.total,
                    )
                    .on_press(move |s: &mut State| s.character_history(older, false)),
                )
                .child(
                    sk::button_enabled(
                        "characters-history-newer",
                        s.t(strings::characters_history_newer()),
                        Some('\u{f054}'),
                        false,
                        browse && page.offset > 0,
                    )
                    .on_press(move |s: &mut State| s.character_history(newer, false)),
                )
                .child(spacer()),
        );
        content=content.child(super::super::character_history_actions::view(s));
    }
    let footer = row().w_full().padding(16.0)
            .gap(8.0)
            .child(
                sk::button_enabled(
                    "characters-history-refresh",
                    tr(s, "settings.characters.reload", "Перезагрузить"),
                    Some('\u{f021}'),
                    false,
                    browse,
                )
                .on_press(|s: &mut State| s.character_history(0, true)),
            )
            .child(spacer())
            .child(
                sk::button_enabled(
                    "characters-history-close",
                    tr(s, "rune.api.close", "Закрыть"),
                    None,
                    false,
                    browse,
                )
                .on_press(|s: &mut State| if s.characters_ui.history.as_ref().is_some_and(|h|h.pending.is_none()&&h.actions.browse()){s.characters_ui.history=None;}),
            );
    Dialog::new(
        "characters-history-dialog",
        format!(
            "{} — {}",
            s.t(strings::characters_history_open()),
            s.t(character_definition(s.characters_ui.selected).name)
        ),
    )
    .width(940.0)
    .fit()
    .open(true)
    .close_label(tr(s, "rune.api.close", "Закрыть"))
    .close_disabled(!browse)
    .on_close(|s: &mut State| s.characters_ui.history = None)
    .child(col().w_full().shrink().min_h(0.0).scroll(ScrollSpec::default()).child(content))
    .child(footer)
    .build(&sk::form_kit(), layer);
}
fn editor(s: &State, layer: &mut Vec<El>) -> El {
    let ui = &s.characters_ui;
    let selected = ui.selected;
    let active = s.selection.is_some_and(|v| v.character == selected);
    let header = row()
        .key("characters-header")
        .w_full()
        .min_h(56.0)
        .items_center()
        .gap(14.0)
        .child(portrait(s, selected, 56.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(label(s.t(character_definition(selected).name), 20.0, 700.0, TEXT).wrap())
                .child(sk::hint(format!("id: {selected}")))
                .child(sk::hint(if active {
                    tr(
                        s,
                        "settings.characters.chat-identity",
                        "Активный собеседник",
                    )
                } else {
                    tr(
                        s,
                        "settings.characters.config-only",
                        "Выбрана для настройки",
                    )
                })),
        );
    let status = if ui.conflict {
        s.t(strings::characters_conflict())
    } else if let Some(error) = &ui.error {
        error.clone()
    } else if ui.pending() {
        tr(
            s,
            "settings.characters.saving",
            "Сохранение настроек на диск…",
        )
    } else if ui.dirty() {
        s.t(strings::characters_unsaved())
    } else {
        tr(s, "settings.characters.no-changes", "Изменений нет")
    };
    let buttons = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(
            label(
                status,
                11.0,
                400.0,
                if ui.conflict || ui.error.is_some() {
                    DANGER
                } else {
                    MUTED
                },
            )
            .grow(1.0)
            .min_w(0.0)
            .wrap(),
        )
        .child(
            sk::button_enabled(
                "characters-discard",
                s.t(strings::api_cancel()),
                None,
                false,
                ui.dirty() && !ui.pending(),
            )
            .h(34.0)
            .on_press(|s: &mut State| s.character_discard()),
        )
        .child(
            sk::button_enabled(
                "characters-save",
                if ui.retry {
                    tr(s, "settings.characters.retry-save", "Повторить")
                } else {
                    s.t(strings::api_save())
                },
                None,
                true,
                s.characters_live()
                    && (ui.retry
                        || (!ui.pending() && ui.dirty() && !ui.conflict && !s.settings_locked())),
            )
            .h(34.0)
            .on_press(|s: &mut State| s.character_save()),
        );
    let sections = col()
        .w_full()
        .gap(12.0)
        .child(prompt(s, layer))
        .child(provider(s, layer))
        .child(debug(s))
        .child(history(s))
        .child(sk::collapsible(
            s,
            "characters-maintenance",
            tr(s, "settings.characters.maintenance", "Обслуживание"),
            None,
            '\u{f013}',
            false,
            super::super::character_memory::maintenance_entry(s),
        ))
        .child(sk::collapsible(
            s,
            "characters-danger",
            tr(
                s,
                "settings.characters.danger",
                "Опасная зона — все персонажи",
            ),
            None,
            '\u{f071}',
            false,
            label(
                tr(
                    s,
                    "settings.characters.danger-note",
                    "Глобальные операции удаления пока недоступны.",
                ),
                12.0,
                400.0,
                DANGER,
            )
            .wrap(),
        ));
    col()
        .key("characters-detail")
        .grow(1.0)
        .min_w(350.0)
        .h_full()
        .min_h(0.0)
        .radius(12.0)
        .fill(c(SETTINGS_PANEL))
        .border(1.0, c(SETTINGS_BORDER))
        .padding(12.0)
        .gap(14.0)
        .child(header)
        .child(buttons)
        .child(
            col()
                .key("characters-detail-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(sections),
        )
}
pub fn view(s: &State, layer: &mut Vec<El>) -> El {
    let width = (s.characters_ui.workspace_width - 9.0).max(1.0);
    let sidebar = (width * s.characters_ui.sidebar_ratio).clamp(240.0, (width - 350.0).max(240.0));
    let page = row()
        .key("characters-workspace")
        .w_full()
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .gap(0.0)
        .on_layout_tx(|s: &mut State, r, tx| {
            if (s.characters_ui.workspace_width - r[2]).abs() > 0.5 {
                s.characters_ui.workspace_width = r[2];
            } else {
                tx.live_only();
            }
        })
        .child(library(s, sidebar))
        .child(
            el().key("characters-splitter")
                .w(9.0)
                .h_full()
                .hit()
                .cursor(Cursor::ResizeColumn)
                .hover_fill(c(SETTINGS_BUTTON_HOVER))
                .on_drag(|s: &mut State, d, _| {
                    let width = (s.characters_ui.workspace_width - 9.0).max(1.0);
                    let max = (width - 350.0).max(240.0);
                    match d.phase {
                        Phase::Down => {
                            d.data = (width * s.characters_ui.sidebar_ratio).clamp(240.0, max)
                        }
                        Phase::Move => {
                            s.characters_ui.sidebar_ratio =
                                (d.data + d.dx).clamp(240.0, max) / width
                        }
                        Phase::Up if d.cancelled() => {
                            s.characters_ui.sidebar_ratio = d.data / width
                        }
                        Phase::Up => {}
                    }
                }),
        )
        .child(editor(s, layer));
    history_dialog(s, layer);
    super::super::character_memory::view(s, layer);
    super::super::character_inspector::view(s, layer);
    page
}
