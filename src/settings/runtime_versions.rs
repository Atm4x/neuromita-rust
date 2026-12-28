use super::*;
use crate::ai_contract::AiService;
use std::collections::{BTreeMap, HashMap};

pub(super) enum RuntimeEdit<'a> {
    Worker {
        package: &'a str,
        model: &'a str,
        engine: Option<&'a InstalledWorkerReference>,
    },
    Selection(AiService, Option<&'a SpeechModelReference>),
    TtsPreferences,
    AsrPreferences,
    VoiceSet,
    Conversion(&'a SpeechModelReference),
    Rvc {
        target: Option<&'a SpeechModelReference>,
        engine: &'a InstalledWorkerReference,
    },
    Knowledge(Option<&'a NativeKnowledgeSelection>),
}

#[derive(Default)]
pub(super) struct RuntimeVersions {
    workers: BTreeMap<String, BTreeMap<String, u64>>,
    tts: u64,
    asr: u64,
    tts_preferences: u64,
    asr_preferences: u64,
    asr_enabled: u64,
    voice_set: u64,
    local_voice: u64,
    rvc: u64,
    inactive_rvc: HashMap<SpeechModelReference, u64>,
}

impl RuntimeVersions {
    fn worker(&self, package: &str, model: &str) -> u64 {
        self.workers
            .get(package)
            .and_then(|entries| entries.get(model))
            .copied()
            .unwrap_or_default()
    }

    pub(super) fn last_change(&self, edit: RuntimeEdit<'_>, state: &State) -> u64 {
        let installed = |model: &InstalledWorkerReference| {
            self.worker(&model.package_id, &model.model_id)
                .max(state.section_revision::<TensorRtSettings>())
        };
        let speech = &state.section::<SpeechSettings>().value;
        let active = speech.tts_model.as_ref();
        let binding = |model: &SpeechModelReference| {
            model.worker_id().map_or(0, |package| {
                self.worker(package, &model.model_id)
                    .max(state.section_revision::<TensorRtSettings>())
            })
        };
        let last = match edit {
            RuntimeEdit::Worker {
                package,
                model,
                engine,
            } => {
                let mut last = self
                    .worker(package, model)
                    .max(state.section_revision::<TensorRtSettings>());
                if let Some(engine) = engine {
                    let target = SpeechModelReference::rust(model, package);
                    last = last
                        .max(self.conversion_revision(speech, Some(&target)))
                        .max(installed(engine));
                }
                last
            }
            RuntimeEdit::Selection(service, target) => {
                let selected = match service {
                    AiService::Tts => self.tts,
                    AiService::Asr if target.is_none() => self.asr.max(self.asr_enabled),
                    AiService::Asr => self.asr,
                    _ => return state.snapshot.revision,
                };
                selected.max(target.map_or(0, binding))
            }
            RuntimeEdit::TtsPreferences => self.tts.max(self.tts_preferences),
            RuntimeEdit::AsrPreferences => self.asr.max(self.asr_preferences),
            RuntimeEdit::VoiceSet => self.tts.max(self.voice_set),
            RuntimeEdit::Conversion(target) => self.tts.max(binding(target)),
            RuntimeEdit::Rvc { target, engine } => self
                .conversion_revision(speech, target)
                .max(installed(engine))
                .max(target.or(active).map_or(0, binding)),
            RuntimeEdit::Knowledge(next) => {
                let mut last = state.section_revision::<NativeKnowledgeSettings>();
                if let Some(selection) = next {
                    last = last.max(installed(&selection.embedding));
                    if let Some(reranker) = &selection.reranker {
                        last = last.max(installed(&reranker.model));
                    }
                }
                last
            }
        };
        last.max(state.initial_revision)
    }

    fn conversion_revision(
        &self,
        speech: &SpeechSettings,
        target: Option<&SpeechModelReference>,
    ) -> u64 {
        let active = self.tts.max(self.rvc);
        let Some(model) = target.filter(|m| Some(*m) != speech.tts_model.as_ref()) else {
            return active;
        };
        let last = self.inactive_rvc.get(model).copied().unwrap_or_default();
        if speech.inactive_conversions().any(|(id, _)| id == model) {
            return last;
        }
        // Only the first assignment inherits the live local voice and its default engine.
        last.max(active).max(self.voice_set).max(self.local_voice)
    }

    fn record_inactive(&mut self, old: &SpeechSettings, new: &SpeechSettings, revision: u64) {
        if old.inactive_conversions().eq(new.inactive_conversions()) {
            return;
        }
        let mut previous: HashMap<_, _> = old.inactive_conversions().collect();
        for (model, engine) in new.inactive_conversions() {
            if previous.remove(model) != Some(engine) {
                self.inactive_rvc.insert(model.clone(), revision);
            }
        }
        for model in previous.into_keys() {
            self.inactive_rvc.insert(model.clone(), revision);
        }
    }

    fn mark(&mut self, package: &str, model: &str, revision: u64) {
        self.workers
            .entry(package.to_owned())
            .or_default()
            .insert(model.to_owned(), revision);
    }

    fn record_bindings<T: PartialEq>(
        &mut self,
        before: &BTreeMap<String, BTreeMap<String, T>>,
        after: &BTreeMap<String, BTreeMap<String, T>>,
        revision: u64,
    ) {
        // Keep the last revision even for deleted keys to detect removal and re-addition.
        for (package, models) in before {
            let next = after.get(package);
            for (model, value) in models {
                if next.and_then(|entries| entries.get(model)) != Some(value) {
                    self.mark(package, model, revision);
                }
            }
        }
        for (package, models) in after {
            let previous = before.get(package);
            for model in models.keys() {
                if previous.is_none_or(|entries| !entries.contains_key(model)) {
                    self.mark(package, model, revision);
                }
            }
        }
    }

    pub(super) fn record(&mut self, before: &AppSettings, after: &AppSettings, revision: u64) {
        if before.native_workers != after.native_workers {
            self.record_bindings(&before.native_workers.0, &after.native_workers.0, revision);
        }
        if before.worker_inference != after.worker_inference {
            self.record_bindings(
                &before.worker_inference.0,
                &after.worker_inference.0,
                revision,
            );
        }
        let (old, new) = (&before.speech, &after.speech);
        if old == new && before.native_knowledge == after.native_knowledge {
            return;
        }
        self.record_inactive(old, new, revision);
        if old.tts != new.tts && new.tts.clone().with_voice_bindings_from(&old.tts) != old.tts {
            self.tts_preferences = revision;
        }
        if old.asr != new.asr {
            self.asr_preferences = revision;
        }
        if old.asr.enabled != new.asr.enabled {
            self.asr_enabled = revision;
        }
        if old.tts.local_language != new.tts.local_language
            || old.tts.default_voice_id != new.tts.default_voice_id
            || old.tts.character_voice_ids != new.tts.character_voice_ids
        {
            self.local_voice = revision;
        }
        for service in [AiService::Tts, AiService::Asr] {
            let (previous, next) = (old.model_ref(service), new.model_ref(service));
            if previous != next {
                if service == AiService::Tts {
                    self.tts = revision;
                } else {
                    self.asr = revision;
                }
                for model in previous.into_iter().chain(next) {
                    if let Some(package) = model.worker_id() {
                        self.mark(package, &model.model_id, revision);
                    }
                }
            }
        }
        if old.voice_set != new.voice_set {
            self.voice_set = revision;
        }
        if old.rvc_model != new.rvc_model {
            self.rvc = revision;
        }
        if old.tts_conversion != new.tts_conversion {
            for (from, to) in [(old, new), (new, old)] {
                for (package, models) in &from.tts_conversion {
                    for model in models {
                        if !to
                            .tts_conversion
                            .get(package)
                            .is_some_and(|set| set.contains(model))
                        {
                            self.mark(package, model, revision);
                        }
                    }
                }
            }
        }
        let previous_knowledge = before.native_knowledge.0.as_ref();
        let next_knowledge = after.native_knowledge.0.as_ref();
        for (previous, next) in [
            (old.rvc_model.as_ref(), new.rvc_model.as_ref()),
            (
                previous_knowledge.map(|k| &k.embedding),
                next_knowledge.map(|k| &k.embedding),
            ),
            (
                previous_knowledge
                    .and_then(|k| k.reranker.as_ref())
                    .map(|r| &r.model),
                next_knowledge
                    .and_then(|k| k.reranker.as_ref())
                    .map(|r| &r.model),
            ),
        ] {
            if previous != next {
                for model in previous.into_iter().chain(next) {
                    self.mark(&model.package_id, &model.model_id, revision);
                }
            }
        }
    }
}
