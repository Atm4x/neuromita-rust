//! Canonical settings choices projected from the existing Hub owner.
use super::Hub;
use neuromita::{
    ai_runtime::{AiService, voice_set::VoiceSetReference},
    settings::{InstalledWorkerReference, SpeechModelReference},
};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, PartialEq, Eq)]
pub(in crate::desktop) struct Choice<R> {
    pub key: String,
    pub title: String,
    pub reference: R,
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::desktop) struct SpeechChoice {
    pub model: Choice<SpeechModelReference>,
    pub badge: Option<String>,
}

impl Hub {
    pub(in crate::desktop) fn speech_choices(&self, service: AiService) -> Vec<SpeechChoice> {
        let mut seen = HashSet::new();
        let mut choices = Vec::new();
        for model in self.packages.iter().flat_map(|p| &p.models) {
            for receipt in model.receipts.iter().filter(|r| r.service == service && r.selectable) {
                let reference = SpeechModelReference::rust(&receipt.reference.model_id, &receipt.reference.package_id);
                let key = reference.variant_key();
                if seen.insert(key.clone()) {
                    choices.push(SpeechChoice {
                        model: Choice { key, title: model.title.clone(), reference },
                        badge: model.execution.as_ref().map(|(backend, _, _)| backend.as_str().to_uppercase()),
                    });
                }
            }
        }
        choices
    }

    pub(in crate::desktop) fn speech_available(&self, service: AiService, selected: &SpeechModelReference) -> bool {
        self.packages.iter().flat_map(|p| &p.models).flat_map(|m| &m.receipts).any(|r| {
            r.service == service && r.selectable && r.reference.model_id == selected.model_id
                && selected.source_key() == Some(r.reference.package_id.as_str())
        })
    }

    pub(in crate::desktop) fn knowledge_choices(&self, service: AiService) -> Vec<Choice<InstalledWorkerReference>> {
        let mut seen = HashSet::new();
        let mut choices = Vec::new();
        for model in self.packages.iter().flat_map(|p| &p.models) {
            for receipt in model.receipts.iter().filter(|r| r.service == service && r.selectable) {
                let key = format!("{}:{}", receipt.reference.package_id, receipt.reference.model_id);
                if seen.insert(key.clone()) {
                    choices.push(Choice { key, title: model.title.clone(), reference: receipt.reference.clone() });
                }
            }
        }
        choices
    }

    pub(in crate::desktop) fn voice_choices(&self) -> Vec<Choice<VoiceSetReference>> {
        self.voice_inventory.as_ref().and_then(|r| r.as_ref().ok()).map(|inventory| {
            inventory.installed.iter().map(|r| Choice {
                key: format!("{}@{}", r.identity.id, r.identity.revision),
                title: format!("{}, {}, {}", r.name, r.locale, r.version),
                reference: r.identity.clone(),
            }).collect()
        }).unwrap_or_default()
    }

    pub(in crate::desktop) fn available_backends(&self) -> BTreeMap<&'static str, bool> {
        let mut available = BTreeMap::new();
        for backend in self.packages.iter().flat_map(|p| &p.backends).filter(|b| b.available) {
            available.entry(backend.title())
                .and_modify(|ready| *ready |= backend.missing.is_none())
                .or_insert(backend.missing.is_none());
        }
        available
    }
}
