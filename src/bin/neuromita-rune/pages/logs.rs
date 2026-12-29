use super::super::{
    components::{button, header},
    log_state::{self, Order, Scope},
    resource_state::LogsIntent,
    settings_kit as sk,
    state::{Page, State},
    theme::*,
};
use neuromita::localization::i18n;
use rune::{El, TextStyle, col, row};

fn background(s: &State, binding: super::super::resource_state::LogsBinding) -> Option<El> {
    use super::super::state::activity::Activity;
    let active = s.activities();
    if active.iter().all(Option::is_none) {
        return None;
    }
    let heading = s.t(i18n("rune.logs.jobs.title", "Фоновые задачи"));
    let mut list = row()
        .key("logs-jobs")
        .w_full()
        .items_center()
        .flex_wrap()
        .gap(8.0)
        .child(label(heading, 13.0, 650.0, MUTED));
    for activity in active.into_iter().flatten() {
        let (key, caption) = match activity {
            Activity::Model => (
                "logs-job-model",
                i18n("rune.logs.jobs.model", "Модели и голоса"),
            ),
            Activity::Update => (
                "logs-job-update",
                i18n("rune.logs.jobs.update", "Обновление приложения"),
            ),
            Activity::Beats => (
                "logs-job-beats",
                i18n("rune.logs.jobs.beats", "Индексация музыки"),
            ),
            Activity::StoppingBeats => (
                "logs-job-beats-stop",
                i18n("rune.logs.jobs.beats-stop", "Отмена индексации…"),
            ),
            Activity::Export => (
                "logs-job-export",
                i18n("rune.logs.jobs.export", "Экспорт данных"),
            ),
            Activity::Profile => (
                "logs-job-profile",
                i18n("rune.logs.jobs.profile", "Перенос настроек"),
            ),
        };
        list = list.child(
            button(key, s.t(caption), std::convert::identity)
                .disabled(!s.can_open_activity(activity))
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    s.logs_intent(binding, LogsIntent::Activity(activity), tx)
                })
                .build(),
        );
    }
    Some(list)
}

pub fn view(s: &State) -> El {
    let Some(u) = s.logs_read() else {
        return rune::el();
    };
    let binding = u.binding;
    let search_label = s.t(i18n("rune.logs.filter", "Поиск по журналу"));
    let search = rune_kit::TextInput::new(u.search)
        .label(search_label.clone())
        .placeholder(search_label)
        .width(None)
        .height(38.0)
        .text_style(TextStyle::new(13.0, 400.0))
        .leading_icon(&rune_kit::glyphs::SEARCH)
        .on_edit_opt(move |s: &mut State| s.log_search_at(binding))
        .on_change(move |s: &mut State, tx: &mut rune::Tx| {
            s.logs_intent(binding, LogsIntent::Search, tx)
        })
        .build(&sk::form_kit())
        .key("logs-search");
    let filter_bar = row()
        .key("logs-filters")
        .w_full()
        .items_center()
        .flex_wrap()
        .gap(8.0)
        .child(col().grow(1.0).min_w(180.0).child(search))
        .child(
            button(
                "logs-scope",
                s.t(match u.scope {
                    Scope::All => i18n("rune.logs.scope_all", "Все источники"),
                    Scope::Requests => i18n("rune.logs.scope_requests", "Запросы к модели"),
                    Scope::Services => i18n("rune.logs.scope_services", "Службы и запуск"),
                }),
                std::convert::identity,
            )
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                s.logs_intent(binding, LogsIntent::Scope, tx)
            })
            .build(),
        )
        .child(
            button(
                "logs-order",
                s.t(match u.order {
                    Order::Chronological => i18n("rune.logs.sort_oldest", "Сначала старые"),
                    Order::Newest => i18n("rune.logs.sort_newest", "Сначала новые"),
                    Order::IssuesFirst => i18n("rune.logs.sort_issues", "Сначала ошибки"),
                }),
                std::convert::identity,
            )
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                s.logs_intent(binding, LogsIntent::Order, tx)
            })
            .build(),
        )
        .child(
            button(
                "logs-reset",
                s.t(i18n("rune.logs.clear", "Сбросить")),
                std::convert::identity,
            )
            .disabled(!u.issues_only && !u.filtered && u.search.text.is_empty())
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                s.logs_intent(binding, LogsIntent::ResetQuery, tx)
            })
            .build(),
        );
    let top = row()
        .w_full()
        .items_center()
        .gap(8.0)
        .flex_wrap()
        .child(
            header(
                s,
                Page::Logs,
                s.t(i18n(
                    "rune.library.logs.subtitle",
                    "Живой журнал текущего сеанса · до 500 строк · каждые 2 с",
                )),
            )
            .grow(1.0)
            .min_w(0.0),
        )
        .child(
            button(
                "logs-refresh",
                s.t(i18n("rune.refresh", "Обновить")),
                std::convert::identity,
            )
            .disabled(u.loading || u.path.is_none())
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                s.logs_intent(binding, LogsIntent::Refresh, tx)
            })
            .build(),
        )
        .child(
            button(
                "logs-copy",
                s.t(i18n("rune.diagnostics.copy", "Копировать")),
                std::convert::identity,
            )
            .disabled(u.error.is_some() || u.empty)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                s.logs_intent(binding, LogsIntent::Copy, tx)
            })
            .build(),
        )
        .child(
            button(
                "logs-sandbox-debug",
                s.t(i18n("rune.library.logs.diagnostics", "Диагностика")),
                std::convert::identity,
            )
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                s.logs_intent(binding, LogsIntent::Diagnostics, tx)
            })
            .build(),
        )
        .child(
            button(
                "logs-folder",
                s.t(i18n("rune.library.logs.folder", "Папка логов")),
                std::convert::identity,
            )
            .disabled(u.path.and_then(|p| p.parent()).is_none())
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                s.logs_intent(binding, LogsIntent::OpenFolder, tx)
            })
            .build(),
        );
    let message = if u.error.is_some() {
        label(
            s.t(i18n("rune.logs.read_error", "Не удалось прочитать журнал.")),
            13.0,
            400.0,
            DANGER,
        )
        .wrap()
    } else if u.empty {
        body(if u.loading {
            s.t(i18n("rune.library.logs.reading", "Чтение журнала…"))
        } else if u.filtered && u.total > 0 {
            s.t(i18n(
                "rune.logs.no_match",
                "Нет записей по заданным условиям.",
            ))
        } else if u.issues_only {
            s.t(i18n("rune.logs.no_issues", "Ошибок и предупреждений нет."))
        } else {
            s.t(i18n(
                "rune.library.logs.empty",
                "В журнале пока нет записей.",
            ))
        })
    } else {
        let k = kit();
        rune_kit::LogView::new(State::logs_document)
            .style(TextStyle::new(if u.technical { 12.0 } else { 13.5 }, 400.0))
            .palette(log_state::palette(&k))
            .plain()
            .wrap(true)
            .wrap_anywhere(true)
            .stick_bottom(u.order == Order::Chronological)
            .pad_x(0.0)
            .pad_y(0.0)
            .build(s, &k)
            .key(if u.revision == 0 {
                format!("logs-document-{}", u.document_epoch)
            } else {
                format!("logs-document-{}-{}", u.document_epoch, u.revision)
            })
    };
    col()
        .key("page-logs")
        .w_full()
        .h_full()
        .padding(PAGE_PAD)
        .gap(16.0)
        .fill(c(BACKGROUND))
        .child(top)
        .children(background(s, binding))
        .child(
            row()
                .w_full()
                .items_center()
                .flex_wrap()
                .gap(12.0)
                .child(label(
                    s.t(if u.technical {
                        i18n("rune.logs.technical", "Технический журнал")
                    } else {
                        i18n("rune.logs.simple", "Понятный журнал")
                    }),
                    13.0,
                    650.0,
                    MUTED,
                ))
                .child(
                    button(
                        "logs-toggle",
                        s.t(if u.technical {
                            i18n("rune.logs.simple", "Понятный журнал")
                        } else {
                            i18n("rune.logs.technical", "Технический журнал")
                        }),
                        std::convert::identity,
                    )
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                        s.logs_intent(binding, LogsIntent::Toggle, tx)
                    })
                    .build(),
                )
                .child(
                    button(
                        "logs-issues",
                        if u.issues_only {
                            s.t(i18n("rune.logs.show_all", "Показать все записи"))
                        } else {
                            format!(
                                "{} · {}",
                                s.t(i18n("rune.logs.issues", "Ошибки и предупреждения")),
                                u.issues
                            )
                        },
                        std::convert::identity,
                    )
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                        s.logs_intent(binding, LogsIntent::ToggleIssues, tx)
                    })
                    .build(),
                )
                .child(label(
                    format!(
                        "{} {} / {}",
                        s.t(i18n("rune.logs.shown", "Показано")),
                        u.shown,
                        u.total
                    ),
                    12.0,
                    500.0,
                    MUTED,
                ))
                .children(u.failure.map(|failure| {
                    button(
                        "logs-inspect-http",
                        format!(
                            "{} · HTTP {}",
                            s.t(i18n("rune.logs.inspect_http", "Последний отказ в выборке")),
                            failure.status
                        ),
                        std::convert::identity,
                    )
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                        s.logs_intent(binding, LogsIntent::InspectHttp(failure), tx)
                    })
                    .build()
                })),
        )
        .child(filter_bar)
        .children(u.folder_error.map(|_| {
            label(
                s.t(i18n("rune.logs.folder_error", "Не удалось открыть папку.")),
                13.0,
                400.0,
                DANGER,
            )
            .wrap()
        }))
        .child(
            panel()
                .key("logs-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .padding(14.0)
                .child(message),
        )
}
