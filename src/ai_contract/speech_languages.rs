//! Built-in speech language labels. Worker-specific capabilities are validated at inference.

use std::{collections::BTreeMap, sync::OnceLock};

use serde::Deserialize;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct AsrLanguageOption {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct AsrLanguageCapability {
    pub default: String,
    pub hint: String,
    pub choices: Vec<AsrLanguageOption>,
}

pub fn asr_language_capability(plugin_id: &str) -> Option<&'static AsrLanguageCapability> {
    static LANGUAGES: OnceLock<BTreeMap<String, AsrLanguageCapability>> = OnceLock::new();
    let family = match plugin_id {
        id if id.starts_with("whisper_") => "whisper",
        id if id.starts_with("gigaam_") => "gigaam",
        id => id,
    };
    LANGUAGES
        .get_or_init(|| {
            serde_json::from_str(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/resources/native-workers/asr-languages.json"
            )))
            .expect("bundled ASR languages must be valid")
        })
        .get(family)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_catalog_has_valid_options() {
        let google = asr_language_capability("google").unwrap();
        assert_eq!(google.default, "ru-RU");
        assert_eq!(google.choices.len(), 102);
        assert!(google.choices.iter().any(|choice| choice.id == "en-US"));
        let whisper = asr_language_capability("whisper").unwrap();
        assert_eq!(whisper.choices.len(), 101);
        assert_eq!(whisper.choices[0].id, "auto");
        assert_eq!(asr_language_capability("gigaam").unwrap().choices.len(), 1);
        assert_eq!(asr_language_capability("whisper_large_v3"), Some(whisper));
        assert_eq!(
            asr_language_capability("gigaam_v3_ctc").unwrap().default,
            "ru"
        );
        assert!(asr_language_capability("unknown").is_none());
    }
}
