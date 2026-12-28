//! Bounded projection of the native session log; Rune owns virtual rows and styling.
use super::theme::{self, c};
use rune_kit::{AnsiLog, AnsiPalette, Kit};

use super::{
    features::logs::{LogDelta, Logs, ReadPlan},
    file_work::FileWork,
    log_reader::LogCursor,
    state::State,
};
use std::{path::PathBuf, time::Duration};
use uuid::Uuid;

use super::features::logs::Projection;
use super::log_document::LogDocument;
use neuromita::{
    diagnostics::attempt::{Attempt, ResultKind},
    localization::i18n,
};

#[derive(Default)]
struct Format {
    technical: bool,
    labels: Labels,
}
struct Labels {
    number: String,
    success: String,
    busy: String,
    timeout: String,
    connection: String,
    invalid: String,
    unavailable: String,
    other: String,
    retry: String,
    ms: String,
    system: String,
    provider: String,
    generation: String,
    desktop: String,
    startup: String,
    worker: String,
    capture: String,
    acceptance: String,
    context_preparation: String,
    retrieval: String,
}
impl Default for Labels {
    fn default() -> Self {
        Self::new(|text| text.source().to_owned())
    }
}
impl Labels {
    fn new(t: impl Fn(neuromita::localization::LocalizedText) -> String) -> Self {
        Self {
            number: t(i18n("rune.logs.number", "Попытка")),
            success: t(i18n("rune.logs.success", "Ответ получен")),
            busy: t(i18n(
                "rune.logs.busy",
                "Сервис временно недоступен (HTTP 503)",
            )),
            timeout: t(i18n("rune.logs.timeout", "Истекло время ожидания ответа")),
            connection: t(i18n("rune.logs.connection", "Ошибка соединения")),
            invalid: t(i18n("rune.logs.invalid", "Некорректный ответ")),
            unavailable: t(i18n("rune.logs.unavailable", "Провайдер недоступен")),
            other: t(i18n("rune.logs.other", "Ошибка генерации")),
            retry: t(i18n("rune.logs.retry", "Повтор через")),
            ms: t(i18n("rune.logs.ms", "мс")),
            system: t(i18n("rune.logs.system", "Система")),
            provider: t(i18n("rune.logs.provider", "Запрос к провайдеру")),
            generation: t(i18n("rune.logs.generation", "Генерация")),
            desktop: t(i18n("rune.logs.desktop", "Приложение")),
            startup: t(i18n("rune.logs.startup", "Запуск")),
            worker: t(i18n("rune.logs.worker", "Фоновая служба")),
            capture: t(i18n("rune.logs.capture", "Распознавание речи")),
            acceptance: t(i18n("rune.logs.acceptance", "Обработка ответа")),
            context_preparation: t(i18n(
                "rune.logs.context_preparation",
                "Подготовка контекста",
            )),
            retrieval: t(i18n("rune.logs.retrieval", "Поиск в памяти")),
        }
    }
}

impl Format {
    fn line(&self, line: &str) -> String {
        let mut words = line.split_whitespace();
        let first = words.next().unwrap_or_default();
        let (time, level) = match chrono::DateTime::parse_from_rfc3339(first) {
            Ok(t) => (
                format!("{} ", t.to_rfc3339()),
                words.next().unwrap_or_default(),
            ),
            Err(_) => (String::new(), first),
        };
        let level = match level {
            "INFO" | "WARN" | "ERROR" | "DEBUG" | "TRACE" => level,
            _ => "INFO",
        };
        let prefix = format!("{time}{level}");
        let labels = &self.labels;
        if let Some(event) = Attempt::parse(line) {
            if self.technical {
                return format!(
                    "{prefix} provider={} model={} attempt={} result={:?} retry_ms={:?}",
                    event.provider, event.model, event.number, event.result, event.retry_ms
                );
            }
            let reason = match event.result {
                ResultKind::Http(503) => labels.busy.clone(),
                ResultKind::Http(code) => format!("HTTP {code}"),
                ResultKind::Timeout => labels.timeout.clone(),
                ResultKind::Connection => labels.connection.clone(),
                ResultKind::InvalidResponse => labels.invalid.clone(),
                ResultKind::Unavailable => labels.unavailable.clone(),
                ResultKind::Success => labels.success.clone(),
                ResultKind::Other => labels.other.clone(),
            };
            let retry = event
                .retry_ms
                .map(|ms| format!(" · {} {ms} {}", labels.retry, labels.ms))
                .unwrap_or_default();
            return format!(
                "{prefix} {} · {} · {} {} · {reason}{retry}",
                event.provider, event.model, labels.number, event.number
            );
        }
        let target = line
            .split_once("neuromita::diagnostics::")
            .and_then(|(_, tail)| tail.split_once(": "))
            .map(|(target, _)| target);
        let (name, title) = match target {
            Some("provider") => ("provider", labels.provider.clone()),
            Some("generation") => ("generation", labels.generation.clone()),
            Some("desktop") => ("desktop", labels.desktop.clone()),
            Some("startup") => ("startup", labels.startup.clone()),
            Some("worker") => ("worker", labels.worker.clone()),
            Some("capture") => ("capture", labels.capture.clone()),
            Some("acceptance") => ("acceptance", labels.acceptance.clone()),
            Some("context_preparation") => {
                ("context_preparation", labels.context_preparation.clone())
            }
            Some("retrieval") => ("retrieval", labels.retrieval.clone()),

            _ => ("system", labels.system.clone()),
        };
        let provider = matches!(name, "provider" | "generation");
        let timeout = provider
            && line
                .split_whitespace()
                .any(|field| field == "stage=ProviderTimeout");
        let number = |field: &str| {
            line.split_whitespace().find_map(|token| {
                token
                    .strip_prefix(field)?
                    .strip_prefix('=')?
                    .parse::<u64>()
                    .ok()
            })
        };
        let status = provider
            .then(|| number("http_status").or_else(|| number("status")))
            .flatten()
            .filter(|n| !timeout && (100..600).contains(n));
        if self.technical {
            let mut output = format!("{prefix} target={name}");
            if timeout {
                output.push_str(" stage=ProviderTimeout");
            }
            if let Some(code) = status {
                output.push_str(&format!(" http_status={code}"));
            }
            if name != "system" {
                for field in [
                    "elapsed_ms",
                    "delay_ms",
                    "next_attempt",
                    "max_attempts",
                    "elapsed_us",
                    "suppressed",
                ] {
                    if let Some(value) = number(field) {
                        output.push_str(&format!(" {field}={value}"));
                    }
                }
            }
            output
        } else {
            let mut output = format!("{prefix} · {title}");
            if timeout {
                output.push_str(&format!(" · {}", labels.timeout));
            } else if let Some(code) = status {
                if code == 503 {
                    output.push_str(&format!(" · {}", labels.busy));
                } else {
                    output.push_str(&format!(" · HTTP {code}"));
                }
            }
            if provider
                && let (Some(next), Some(total)) = (number("next_attempt"), number("max_attempts"))
            {
                output.push_str(&format!(" · {} {next}/{total}", labels.number));
            }
            output
        }
    }
    fn project(&self, document: &mut LogDocument, change: Projection<'_>) {
        match change {
            Projection::Reset => document.reset(),
            Projection::Append { line, retained } => document.apply(Projection::Append {
                line: &self.line(line),
                retained,
            }),
        }
    }
}

#[derive(Default)]
pub(super) struct LogUi {
    model: Logs,
    cursor: LogCursor,
    work: Option<(Uuid, FileWork<(LogCursor, LogDelta)>)>,
    document: LogDocument,
    format: Format,
    locale: String,
    revision: u64,
}

impl LogUi {
    pub fn model(&self) -> &Logs {
        &self.model
    }
    pub fn set_folder_error(&mut self, error: Option<String>) -> bool {
        self.model.set_folder_error(error)
    }
    pub fn document(&self) -> &AnsiLog {
        self.document.view()
    }
    pub fn is_empty(&self) -> bool {
        self.model.is_empty()
    }
    pub fn copy_text(&self) -> String {
        self.model
            .lines()
            .map(|line| self.format.line(line))
            .collect::<Vec<_>>()
            .join("\n")
    }
    pub fn technical(&self) -> bool {
        self.format.technical
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn toggle(&mut self) {
        self.format.technical = !self.format.technical;
        self.rebuild();
    }
    fn rebuild(&mut self) {
        self.document = LogDocument::default();
        for (index, line) in self.model.lines().enumerate() {
            self.format.project(
                &mut self.document,
                Projection::Append {
                    line,
                    retained: index + 1,
                },
            );
        }
        self.revision += 1;
    }

    pub fn bind(&mut self, path: PathBuf) {
        if !self.model.bind(path) {
            return;
        }
        self.work = None;
        self.cursor = LogCursor::default();
        self.document.reset();
    }

    pub fn start_read(&mut self, interactive: bool, wake: Option<rune::AppHandle<State>>) -> bool {
        let ticket = Uuid::new_v4();
        let path = match self.model.begin_read(ticket, interactive) {
            ReadPlan::Start(path) => path,
            ReadPlan::Joined => return true,
            ReadPlan::Unchanged => return false,
        };
        let cursor = self.cursor.clone();
        match FileWork::spawn("neuromita-log-read", wake, move || cursor.read(&path)) {
            Ok(work) => {
                self.work = Some((ticket, work));
                interactive
            }
            Err(error) => {
                let loading = self.model.finish_read(ticket).unwrap_or_default();
                self.observe(Err(error)) || loading
            }
        }
    }

    pub fn poll_read(&mut self) -> bool {
        let Some((ticket, result)) = self
            .work
            .as_ref()
            .and_then(|(ticket, work)| work.poll().map(|result| (*ticket, result)))
        else {
            return false;
        };
        self.work = None;
        let Some(loading) = self.model.finish_read(ticket) else {
            return false;
        };
        let delta = result.map(|(cursor, delta)| {
            self.cursor = cursor;
            delta
        });
        self.observe(delta) || loading
    }

    pub fn tick(&mut self, active: bool, now: f64) -> (bool, Option<Duration>) {
        self.model.tick(active, now)
    }

    #[cfg(test)]
    pub(super) fn reading(&self) -> bool {
        self.model.reading()
    }
    #[cfg(test)]
    pub(super) fn scheduled(&self) -> bool {
        self.model.scheduled()
    }

    pub fn observe(&mut self, result: Result<LogDelta, String>) -> bool {
        let document = &mut self.document;
        self.model
            .observe(result, |change| self.format.project(document, change))
    }
}

impl State {
    pub(super) fn sync_log_language(&mut self) -> bool {
        if self.log_ui.locale == self.locale.as_str() {
            return false;
        }
        let labels = Labels::new(|text| self.t(text));
        self.log_ui.format.labels = labels;
        self.log_ui.locale = self.locale.as_str().into();
        if self.log_ui.is_empty() {
            return false;
        }
        self.log_ui.rebuild();
        true
    }
}
pub(super) fn palette(kit: &Kit) -> AnsiPalette {
    let mut palette = AnsiPalette::from_kit(kit);
    palette.default_fg = c(theme::TEXT);
    palette.default_bg = c(theme::PANEL);
    palette.colors[1] = c(theme::DANGER);
    palette.colors[2] = c(theme::SUCCESS);
    palette.colors[3] = c(theme::SETTINGS_WARNING);
    palette.colors[8] = c(theme::SUBTLE);
    palette
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_timeout_wins_over_stale_http_status() {
        let mut view = Format::default();
        let line = "WARN neuromita::diagnostics::generation: text generation failed stage=ProviderTimeout http_status=503";
        assert!(view.line(line).contains("Истекло"));
        assert!(!view.line(line).contains("503"));
        let retry = "WARN neuromita::diagnostics::provider: provider retry scheduled http_status=503 next_attempt=2 max_attempts=3";
        assert!(view.line(retry).contains("HTTP 503"));
        assert!(view.line(retry).contains("2/3"));
        view.technical = true;
        assert!(!view.line(line).contains("503"));
    }
    #[test]
    fn safe_copy_tracks_mode_append_and_rotation() {
        let mut ui = LogUi::default();
        let first = r#"2026-12-27T13:00:00Z WARN generation{request_id=private}: neuromita::diagnostics::attempt: src/file.rs:42: attempt_v1 {"provider":"OpenAI","model":"org/model-3","number":1,"result":{"Http":503},"retry_ms":450}"#;
        let second = r#"WARN neuromita::diagnostics::attempt: attempt_v1 {"provider":"Gemini","model":"gemini-2","number":2,"result":"Timeout","retry_ms":null}"#;
        ui.observe(Ok(LogDelta::fixture(true, first)));
        let readable = ui.copy_text();
        for value in ["OpenAI", "org/model-3", "Попытка 1", "HTTP 503", "450 мс"] {
            assert!(readable.contains(value));
        }
        assert!(!readable.contains("private"));
        ui.toggle();
        assert!(ui.copy_text().contains("result=Http(503)"));
        ui.observe(Ok(LogDelta::fixture(false, second)));
        assert!(ui.copy_text().contains("attempt=2 result=Timeout"));
        ui.toggle();
        let copy = ui.copy_text();
        let (one, two) = copy.split_once('\n').unwrap();
        assert_eq!(one, readable);
        assert!(two.contains("Gemini") && two.contains("Истекло") && !two.contains("503"));
        ui.observe(Ok(LogDelta::fixture(true,"DEBUG Authorization: Bearer private body=private prompt=private\nWARN neuromita::diagnostics::provider: status=503 url=https://private\n")));
        for _ in 0..2 {
            assert!(!ui.copy_text().contains("private"));
            assert!(!ui.copy_text().contains("Gemini"));
            ui.toggle();
        }
    }
}
