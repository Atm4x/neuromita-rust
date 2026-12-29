use super::{
    PresetCatalog, PresetCatalogError, PresetDefinition, PresetId, PresetRecord, PresetTemplate,
    StoredPresets,
};
use crate::generation::{CredentialReference, FallbackPreset, PresetCredentials, SecretKey};

fn denied() -> PresetCatalogError {
    PresetCatalogError::Invalid(
        "API origin changed. Replace or clear the previous API key and reserve keys before continuing.".into(),
    )
}

fn same_origin(a: &str, b: &str) -> bool {
    let parse = |s: &str| {
        reqwest::Url::parse(s).ok().filter(|u| {
            matches!(u.scheme(), "https" | "http")
                && u.has_host()
                && u.username().is_empty()
                && u.password().is_none()
        })
    };
    matches!((parse(a), parse(b)), (Some(left), Some(right)) if left.origin() == right.origin())
}

impl PresetTemplate {
    pub(crate) fn matches_origin(&self, endpoint: &str) -> bool {
        same_origin(&self.endpoint, endpoint)
    }
}

impl PresetRecord {
    fn endpoint(&self) -> Option<&str> {
        match &self.definition {
            PresetDefinition::Gemini(c) => Some(&c.endpoint),
            PresetDefinition::OpenAi(c) => Some(&c.endpoint),
            PresetDefinition::Unconfigured => None,
        }
    }

    pub(super) fn primary_reference(&self) -> Option<&CredentialReference> {
        match &self.definition {
            PresetDefinition::Gemini(c) => Some(&c.credential),
            PresetDefinition::OpenAi(c) => c.credential.as_ref(),
            PresetDefinition::Unconfigured => None,
        }
    }

    fn references(&self) -> impl Iterator<Item = &CredentialReference> {
        self.primary_reference()
            .into_iter()
            .chain(&self.resilience.reserve_keys)
    }
}

impl StoredPresets {
    // Check the final record, including implicit retention and reserve-key deduplication.
    pub(super) fn check_references(
        &self,
        id: PresetId,
        candidate: &PresetRecord,
    ) -> Result<(), PresetCatalogError> {
        let Some(endpoint) = candidate.endpoint() else {
            return Ok(());
        };
        for reference in candidate.references() {
            if self.entries.get(&id).is_some_and(|old| {
                old.endpoint().is_some_and(|url| same_origin(url, endpoint))
                    && old.references().any(|r| r == reference)
            }) {
                continue;
            }
            if self.entries.values().any(|old| {
                old.references().any(|r| r == reference)
                    && old
                        .endpoint()
                        .is_some_and(|url| !same_origin(url, endpoint))
            }) {
                return Err(denied());
            }
        }
        Ok(())
    }

    // A replacement may be a copy of a different key in the same failover plan.
    pub(super) fn check_replacements(
        &self,
        current: &PresetRecord,
        destination: &str,
        added: &[FallbackPreset],
        keys: &[&SecretKey],
        credentials: &dyn PresetCredentials,
    ) -> Result<(), PresetCatalogError> {
        if keys.iter().all(|k| k.expose().is_empty()) {
            return Ok(());
        }
        let targets = current
            .resilience
            .fallbacks
            .iter()
            .chain(added)
            .filter_map(|f| self.entries.get(&f.preset_id));
        for record in std::iter::once(current).chain(targets) {
            if record
                .endpoint()
                .is_none_or(|url| same_origin(url, destination))
            {
                continue;
            }
            for reference in record.references() {
                let saved = match credentials.resolve(reference) {
                    Ok(value) => value,
                    Err(PresetCatalogError::MissingCredential(_)) => continue,
                    Err(_) => return Err(denied()),
                };
                if keys
                    .iter()
                    .any(|k| !k.expose().is_empty() && k.expose() == saved)
                {
                    return Err(denied());
                }
            }
        }
        Ok(())
    }
}

impl PresetCatalog {
    pub(crate) fn probe_key(
        &self,
        id: PresetId,
        destination: &str,
        supplied: Option<SecretKey>,
    ) -> Result<Option<SecretKey>, PresetCatalogError> {
        let state = self.state.read().expect("preset catalog poisoned");
        let record = state
            .stored
            .entries
            .get(&id)
            .ok_or(PresetCatalogError::NotFound(id))?;
        if let Some(key) = supplied {
            state.stored.check_replacements(
                record,
                destination,
                &[],
                &[&key],
                self.credentials.as_ref(),
            )?;
            return Ok(Some(key));
        }
        if record.primary_reference().is_some()
            && record
                .endpoint()
                .is_none_or(|url| !same_origin(url, destination))
        {
            return Err(denied());
        }
        self.record_key(record)
    }
}
