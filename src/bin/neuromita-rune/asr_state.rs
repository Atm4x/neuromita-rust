//! ASR form drafts and observed Core audio state; no local audio owner.
use super::{settings_state::Edit, state::State};
use neuromita::{
    audio::{
        controller::SpeechSessionSnapshot, input_catalog::AudioInputDevice,
        monitor::MonitorSnapshot,
    },
    settings::AsrPreferences,
};
use rune::TextEdit;
use rune_kit::ComboboxState;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Number {
    Delay,
    Chunk,
    Threshold,
    Silence,
    PreBuffer,
    MaxSpeech,
    MinSpeech,
}
impl Number {
    pub const ALL: [Self; 7] = [
        Self::Delay,
        Self::Chunk,
        Self::Threshold,
        Self::Silence,
        Self::PreBuffer,
        Self::MaxSpeech,
        Self::MinSpeech,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::Delay => "delay",
            Self::Chunk => "chunk",
            Self::Threshold => "threshold",
            Self::Silence => "silence",
            Self::PreBuffer => "pre-buffer",
            Self::MaxSpeech => "max-speech",
            Self::MinSpeech => "min-speech",
        }
    }
    pub fn get(self, p: &AsrPreferences) -> u32 {
        match self {
            Self::Delay => p.send_delay_ms,
            Self::Chunk => p.chunk_size,
            Self::Threshold => u32::from(p.vad_threshold_milli),
            Self::Silence => p.silence_ms,
            Self::PreBuffer => p.pre_buffer_ms,
            Self::MaxSpeech => p.max_speech_ms,
            Self::MinSpeech => p.min_speech_ms,
        }
    }
    pub fn set(self, p: &mut AsrPreferences, value: u32) {
        match self {
            Self::Delay => p.send_delay_ms = value,
            Self::Chunk => p.chunk_size = value,
            Self::Threshold => p.vad_threshold_milli = value as u16,
            Self::Silence => p.silence_ms = value,
            Self::PreBuffer => p.pre_buffer_ms = value,
            Self::MaxSpeech => p.max_speech_ms = value,
            Self::MinSpeech => p.min_speech_ms = value,
        }
    }
    pub fn range(self) -> (u32, u32, u32) {
        match self {
            Self::Delay => (500, 30000, 500),
            Self::Chunk => (128, 4096, 128),
            Self::Threshold => (0, 1000, 50),
            Self::Silence => (50, 10000, 50),
            Self::PreBuffer => (0, 5000, 50),
            Self::MaxSpeech => (1000, 120000, 1000),
            Self::MinSpeech => (0, 3000, 50),
        }
    }
    pub fn format(self, value: u32) -> String {
        if self == Self::Chunk {
            value.to_string()
        } else {
            format!(
                "{:.*}",
                if matches!(self, Self::Delay | Self::MaxSpeech) {
                    1
                } else {
                    2
                },
                value as f64 / 1000.0
            )
        }
    }
    pub fn parse(self, value: &str) -> Option<u32> {
        let n = value.trim().replace(',', ".").parse::<f64>().ok()?;
        let n = if self == Self::Chunk { n } else { n * 1000.0 };
        let (min, max, _) = self.range();
        (n.is_finite()
            && n >= f64::from(min) - 0.00001
            && n <= f64::from(max) + 0.00001
            && (n - n.round()).abs() < 0.00001)
            .then(|| n.round() as u32)
    }
}

pub struct ReviewEdit {
    pub revision: u64,
    pub text: TextEdit,
    pub pending: bool,
}

pub struct AsrUi {
    pub devices: Vec<AudioInputDevice>,
    pub monitor: MonitorSnapshot,
    pub session: SpeechSessionSnapshot,
    pub device_combo: ComboboxState,
    pub backend_combo: ComboboxState,
    pub mode_combo: ComboboxState,
    pub recognition_combo: ComboboxState,
    pub partial: Option<neuromita::audio::transcript_bridge::RoutedPartial>,
    pub review: Option<ReviewEdit>,
    pub language_combo: ComboboxState,
    pub numbers: BTreeMap<Number, TextEdit>,
    observed: BTreeMap<Number, u32>,
}
impl Default for AsrUi {
    fn default() -> Self {
        let defaults = AsrPreferences::default();
        Self {
            devices: vec![],
            monitor: Default::default(),
            session: Default::default(),
            device_combo: Default::default(),
            backend_combo: Default::default(),
            mode_combo: Default::default(),
            recognition_combo: Default::default(),
            partial: None,
            review: None,
            language_combo: Default::default(),
            numbers: Number::ALL
                .into_iter()
                .map(|n| (n, TextEdit::new(n.format(n.get(&defaults)))))
                .collect(),
            observed: Default::default(),
        }
    }
}
impl AsrUi {
    pub fn close_popups(&mut self) {
        self.device_combo.close();
        self.backend_combo.close();
        self.mode_combo.close();
        self.recognition_combo.close();
        self.language_combo.close();
    }
    fn changed(&self, n: Number) -> bool {
        self.observed
            .get(&n)
            .is_none_or(|value| self.numbers[&n].text != n.format(*value))
    }
    fn value(&self, n: Number) -> Option<u32> {
        if !self.changed(n) {
            self.observed.get(&n).copied()
        } else {
            n.parse(&self.numbers[&n].text)
        }
    }
    pub fn observe(&mut self, p: &AsrPreferences) {
        for n in Number::ALL {
            let value = n.get(p);
            if self.observed.insert(n, value) != Some(value) {
                self.numbers
                    .get_mut(&n)
                    .unwrap()
                    .replace_text(n.format(value));
            }
        }
    }
}
impl State {
    pub(super) fn live_speech_partial(&self) -> Option<&str> {
        let selection = self.selection?;
        if self.asr_ui.session.phase != neuromita::audio::controller::SpeechSessionPhase::Listening {
            return None;
        }
        let partial = self.asr_ui.partial.as_ref()?;
        (partial.character == selection.character && partial.selection_revision == selection.revision)
            .then_some(partial.text.trim()).filter(|text| !text.is_empty())
    }

    pub(super) fn inline_speech_partial(&self) -> Option<&str> {
        if self.settings.as_ref()?.values.speech.asr.confirm_streamed_text {
            return None;
        }
        self.live_speech_partial()
    }

    pub fn can_confirm_speech_review(&self) -> bool {
        self.sandbox_live()
            && self.asr_ui.review.as_ref().is_some_and(|r| !r.pending && !r.text.text.trim().is_empty())
    }

    pub fn resolve_speech_review(&mut self, confirm: bool) {
        use crate::desktop_common::runtime::Command;
        if confirm && !self.can_confirm_speech_review() { return; }
        let Some(origin) = self.origin() else { return; };
        let Some(review) = self.asr_ui.review.as_ref().filter(|r| !r.pending) else { return; };
        let revision = review.revision;
        let text = confirm.then(|| review.text.text.clone());
        if self.dispatch(Command::ResolveSpeechReview(origin, revision, text)) {
            self.asr_ui.review.as_mut().expect("same review").pending = true;
        }
    }

    pub fn commit_asr_number(&mut self, n: Number, step: i32) {
        if self.settings_locked() || (step == 0 && !self.asr_ui.changed(n)) {
            return;
        }
        let Some(value) = self.asr_ui.value(n) else {
            self.error = Some(self.t(super::strings::ref_asr_invalid_number()));
            return;
        };
        let (min, max, delta) = n.range();
        let value = (i64::from(value) + i64::from(delta) * i64::from(step))
            .clamp(i64::from(min), i64::from(max)) as u32;
        self.asr_ui
            .numbers
            .get_mut(&n)
            .unwrap()
            .replace_text(n.format(value));
        self.edit_settings(Edit::AsrNumbers(vec![(n, value)]));
    }
    pub fn apply_asr_numbers(&mut self) {
        if self.settings_locked() {
            return;
        }
        let mut values = Vec::new();
        for n in Number::ALL {
            if !self.asr_ui.changed(n) {
                continue;
            }
            let Some(value) = self.asr_ui.value(n) else {
                self.error = Some(self.t(super::strings::ref_asr_invalid_number()));
                return;
            };
            values.push((n, value));
        }
        if !values.is_empty() {
            self.edit_settings(Edit::AsrNumbers(values));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeric_contract_preserves_milliseconds_and_bounds() {
        assert_eq!(Number::Delay.parse("3,5"), Some(3500));
        assert_eq!(Number::Threshold.parse("0.55"), Some(550));
        assert_eq!(Number::Chunk.parse("512.5"), None);
        assert_eq!(Number::Silence.parse("NaN"), None);
        assert_eq!(Number::MaxSpeech.parse("121"), None);
        let mut p = AsrPreferences::default();
        Number::Silence.set(&mut p, 650);
        assert_eq!(p.silence_ms, 650);
    }
    #[test]
    fn untouched_display_rounding_does_not_change_persisted_value() {
        let mut p = AsrPreferences::default();
        p.min_speech_ms = 345;
        let mut ui = AsrUi::default();
        ui.observe(&p);
        assert!(!ui.changed(Number::MinSpeech));
        assert_eq!(ui.value(Number::MinSpeech), Some(345));
    }
    #[test]
    fn unrelated_snapshot_does_not_destroy_numeric_draft() {
        let mut p = AsrPreferences::default();
        let mut ui = AsrUi::default();
        ui.observe(&p);
        ui.numbers
            .get_mut(&Number::Delay)
            .unwrap()
            .replace_text("4.5");
        p.merge_chat = false;
        ui.observe(&p);
        assert_eq!(ui.numbers[&Number::Delay].text, "4.5");
        p.send_delay_ms = 4500;
        ui.observe(&p);
        assert_eq!(ui.numbers[&Number::Delay].text, "4.5");
    }
}
