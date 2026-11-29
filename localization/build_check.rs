#![allow(dead_code)]

use std::collections::BTreeMap;

#[path = "../src/localization/catalog.rs"]
mod catalog;
#[path = "../src/localization/error.rs"]
mod error;
#[path = "id.rs"]
mod id;
#[path = "../src/localization/message.rs"]
mod message;

use catalog::{FallbackPolicy, Localizer};
use error::LocalizationError;
use message::{Argument, LocalizedText};

pub fn validate(
    sources: BTreeMap<String, String>,
    bundles: &[(String, String)],
) -> Result<(), LocalizationError> {
    Localizer::from_bundles(
        sources,
        bundles
            .iter()
            .map(|(locale, json)| (locale.as_str(), json.as_str())),
        FallbackPolicy::EnglishThenSource,
    )
    .map(|_| ())
}
