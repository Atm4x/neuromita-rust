//! Bounded projection of the native session log; Rune owns virtual rows and styling.
use rune_kit::{AnsiLog, AnsiPalette, Kit};
use super::theme::{self, c};

use std::collections::VecDeque;
use super::{file_work::FileWork, log_reader::{LogCursor, LogDelta, MAX_BYTES, MAX_LINES}, state::State};
use std::{path::PathBuf, time::Duration};

const LOG_REFRESH_SECONDS: f64 = 2.0;

pub(super) struct LogUi {
    pub path: Option<PathBuf>,
    pub loading: bool,
    cursor: LogCursor,
    work: Option<FileWork<(LogCursor, LogDelta)>>,
    deadline: Option<f64>,
    raw: VecDeque<String>,
    raw_bytes: usize,
    pub document: AnsiLog,
    pub error: Option<String>,
    pub epoch: u64,
}

impl Default for LogUi {
    fn default() -> Self {
        Self { path: None, loading: false, cursor: Default::default(), work: None, deadline: None, raw: VecDeque::new(), raw_bytes: 0, document: AnsiLog::with_max_lines(MAX_LINES).overwrite_cr(false), error: None, epoch: 0 }
    }
}

impl LogUi {
    pub fn bind(&mut self, path: PathBuf) {
        if self.path.as_ref() == Some(&path) { return; }
        self.work = None;
        self.cursor = LogCursor::default();
        self.loading = false;
        self.deadline = None;
        self.reset();
        self.path = Some(path);
    }

    pub fn start_read(&mut self, interactive: bool, wake: Option<rune::AppHandle<State>>) -> bool {
        if self.work.is_some() {
            // An explicit refresh joins the already running read; do not start a second cursor.
            return interactive && !std::mem::replace(&mut self.loading, true);
        }
        let Some(path) = self.path.clone() else { return false; };
        let cursor = self.cursor.clone();
        match FileWork::spawn("neuromita-log-read", wake, move || cursor.read(&path)) {
            Ok(work) => {
                self.work = Some(work);
                self.loading = interactive;
                interactive
            }
            Err(error) => self.observe(Err(error)),
        }
    }

    pub fn poll_read(&mut self) -> bool {
        let Some(result) = self.work.as_ref().and_then(FileWork::poll) else { return false; };
        self.work = None;
        let loading = std::mem::take(&mut self.loading);
        let delta = result.map(|(cursor, delta)| { self.cursor = cursor; delta });
        self.observe(delta) || loading
    }

    pub fn tick(&mut self, active: bool, now: f64) -> (bool, Option<Duration>) {
        if !active { self.deadline = None; return (false, None); }
        let deadline = self.deadline.get_or_insert(now + LOG_REFRESH_SECONDS);
        let refresh = now >= *deadline;
        if refresh { *deadline = now + LOG_REFRESH_SECONDS; }
        (refresh, Some(Duration::from_secs_f64((*deadline - now).max(0.0))))
    }

    #[cfg(test)]
    pub(super) fn reading(&self) -> bool { self.work.is_some() }
    #[cfg(test)]
    pub(super) fn scheduled(&self) -> bool { self.deadline.is_some() }

    pub fn is_empty(&self) -> bool { self.raw.is_empty() }

    pub fn copy_text(&self) -> String {
        let mut text = String::with_capacity(self.raw_bytes);
        for (i, line) in self.raw.iter().enumerate() {
            if i != 0 { text.push('\n'); }
            text.push_str(line);
        }
        text
    }

    pub fn reset(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.raw.clear();
        self.raw_bytes = 0;
        // Complete records always leave the parser at a line boundary. Evict the
        // old rows without restarting sequence IDs: LogView memo keys must never
        // alias a row from a previous file, even across a remount.
        self.document.set_max_lines(Some(0));
        self.document.reset_style();
        self.document.set_max_lines(Some(MAX_LINES));
        self.error = None;
    }

    pub fn observe(&mut self, result: Result<LogDelta, String>) -> bool {
        let delta = match result {
            Ok(delta) => delta,
            Err(error) => {
                if self.error.as_ref() == Some(&error) { return false; }
                self.error = Some(error);
                return true;
            }
        };
        let recovered = self.error.take().is_some();
        if delta.reset { self.reset(); }
        let changed = delta.reset || recovered || !delta.lines.is_empty();
        for line in delta.lines {
            // A complete record always ends with a newline in the native model; even
            // empty records receive a stable sequence number. Copy omits the final delimiter.
            self.document.set_max_lines(Some(MAX_LINES));
            append(&mut self.document, &line);
            self.document.push("\n");
            self.raw_bytes += line.len() + 1;
            self.raw.push_back(line);
            while self.raw.len() > MAX_LINES || self.raw_bytes > MAX_BYTES {
                if let Some(old) = self.raw.pop_front() { self.raw_bytes -= old.len() + 1; }
            }
            self.document.set_max_lines(Some(self.raw.len()));
            debug_assert_eq!(self.document.line_count(), self.raw.len());
        }
        changed
    }
}

fn severity(line: &str) -> Option<&'static str> {
    let mut words = line.split_whitespace();
    let first = words.next();
    let level = match first {
        Some(timestamp) if chrono::DateTime::parse_from_rfc3339(timestamp).is_ok() => words.next(),
        other => other,
    };
    match level {
        Some("ERROR") => Some("\x1b[31m"),
        Some("WARN") => Some("\x1b[33m"),
        Some("INFO") => Some("\x1b[32m"),
        Some("DEBUG" | "TRACE") => Some("\x1b[90m"),
        _ => None,
    }
}

fn append(log: &mut AnsiLog, line: &str) {
    let style = severity(line);
    if let Some(code) = style { log.push(code); }
    // Native log records are plain text; never interpret embedded terminal controls.
    if line.chars().any(|ch| ch.is_control() && ch != '\t') {
        let safe: String = line.chars().map(|ch| if ch.is_control() && ch != '\t' { '\u{fffd}' } else { ch }).collect();
        log.push(&safe);
    } else {
        log.push(line);
    }
    if style.is_some() { log.reset_style(); }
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
    use rune_kit::AnsiColor;

    #[test]
    fn log_projection_keeps_ring_identity_and_sanitizes_controls() {
        let mut ui = LogUi::default();
        let text = "2026-12-01T21:00:00Z  WARN native: fixture\n  continuation ERROR text\nINFO event\nplain WARN string\nERROR failed";
        assert!(ui.observe(Ok(LogDelta::fixture(true, text))));
        assert_eq!(ui.copy_text(), text);
        let style = |ui: &LogUi, i| ui.document.line(i).unwrap().runs().first().and_then(|r| r.style.fg);
        assert_eq!(style(&ui, 0), Some(AnsiColor::Indexed(3)));
        assert_eq!(style(&ui, 1), None);
        assert_eq!(style(&ui, 2), Some(AnsiColor::Indexed(2)));
        assert_eq!(style(&ui, 3), None);
        assert_eq!(style(&ui, 4), Some(AnsiColor::Indexed(1)));
        let old = ui.document.line(4).unwrap().clone();
        let epoch = ui.epoch;
        assert!(!ui.observe(Ok(LogDelta::fixture(false, ""))));
        assert!(ui.observe(Ok(LogDelta::fixture(false, "DEBUG more"))));
        assert_eq!(ui.epoch, epoch);
        assert_eq!(ui.document.line(4), Some(&old));
        assert_eq!(style(&ui, 5), Some(AnsiColor::Indexed(8)));
        let added = (0..499).map(|i| format!("INFO {i}")).collect::<Vec<_>>().join("\n");
        ui.observe(Ok(LogDelta::fixture(false, &added)));
        assert_eq!(ui.document.line_count(), MAX_LINES);
        assert_eq!(ui.document.line(0).unwrap().seq(), 5);
        assert_eq!(ui.epoch, epoch);
        assert!(ui.observe(Err("read error".into())));
        assert!(!ui.observe(Err("read error".into())));
        assert!(ui.observe(Ok(LogDelta::fixture(true, "INFO \x1b[2Kliteral"))));
        assert_eq!(ui.epoch, epoch + 1);
        assert!(ui.error.is_none());
        assert_eq!(ui.document.line(0).unwrap().seq(), 505);
        assert_eq!(ui.document.plain_text(), "INFO �[2Kliteral\n");
        assert_eq!(ui.copy_text(), "INFO \x1b[2Kliteral");
    }

    #[test]
    fn log_projection_evicts_by_bytes_without_rekeying_survivors() {
        let mut ui = LogUi::default();
        let line = "x".repeat(8000);
        for _ in 0..10 { ui.observe(Ok(LogDelta::fixture(false, &line))); }
        assert!(ui.raw_bytes <= MAX_BYTES);
        assert_eq!(ui.document.line_count(), 8);
        assert_eq!(ui.document.line(0).unwrap().seq(), 2);
        assert_eq!(ui.epoch, 0);
    }
}
