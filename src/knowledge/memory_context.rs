use neuromita_knowledge::memory_context::PromptLimits;
#[cfg(test)]
pub(crate) use neuromita_knowledge::memory_context::render_memory_context;
pub use neuromita_knowledge::memory_context::{MemoryBudget, lexical_selected_ids};
pub(crate) use neuromita_knowledge::memory_context::{
    MemoryReservation, RelationSelection, lexical_ranked, lexical_ranked_scoped, priority_rank,
    render_memory_islands, render_ranked_memory_context, render_ranked_memory_context_scoped,
    render_relation_context, tokens,
};

impl From<crate::settings::MemorySettings> for PromptLimits {
    fn from(settings: crate::settings::MemorySettings) -> Self {
        Self {
            prompt_fact_limit: settings.prompt_fact_limit,
            prompt_char_limit: settings.prompt_char_limit,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::{MemoryId, MemoryPriority, MemoryRecord};

    #[test]
    fn python_profiles_fit_full_unicode_facts_and_legacy_settings_remain_bounded() {
        use crate::settings::{AppSettings, MemoryProfile, MemorySettings};
        let legacy: MemorySettings = serde_json::from_str(r#"{"prompt_fact_limit":50}"#).unwrap();
        assert_eq!(legacy.prompt_char_limit, 6_000);
        let content = "я".repeat(crate::memory::MAX_FACT_CHARS);
        let records = (1..=75)
            .map(|n| {
                MemoryRecord::fact(
                    MemoryId(uuid::Uuid::from_u128(n)),
                    MemoryPriority::Critical,
                    &content,
                )
            })
            .collect::<Vec<_>>();
        let reserved = MemoryReservation::default();
        let short = reserved.fill(&records, legacy.into());
        assert_eq!(short.text.unwrap().matches(&content).count(), 2);
        assert_eq!(short.overflow.unwrap().omitted.len(), 73);
        for profile in [
            MemoryProfile::Optimized,
            MemoryProfile::Balanced,
            MemoryProfile::Large,
        ] {
            let mut values = AppSettings::initial_profile();
            profile.apply(&mut values);
            let limit = usize::from(values.memory.prompt_fact_limit);
            let full = reserved.fill(&records[..limit], values.memory.into());
            assert!(full.overflow.is_none());
            assert_eq!(full.text.unwrap().matches(&content).count(), limit);
        }
        for invalid in [5_999, MemorySettings::MAX_PROMPT_CHARS + 1] {
            let settings = MemorySettings {
                prompt_char_limit: invalid,
                ..legacy
            };
            assert!(settings.validate().is_err());
        }
    }
}
