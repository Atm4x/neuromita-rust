use super::{InspectedPythonArchive, PythonArchiveError, PythonIdentityPlan};
use crate::identity::CharacterId;
use crate::timeline::domain::{
    ExternalEventProvenance, ExternalSessionSource, SessionId, SessionProvenance, TimelineStore,
};
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[cfg(feature = "sqlite-system")]
use crate::timeline::storage::SqliteTimelineRepository;

/// A detached, explicitly authorized mapping. This does not reserve identities
/// or write to the destination. Import repeats collision checks
/// inside the same transaction as canonical publication.
#[derive(Debug)]
pub struct BoundPythonArchive<'a> {
    pub source: &'a InspectedPythonArchive,
    pub observers: BTreeMap<String, CharacterId>,
    pub(super) canonical: bool,
}

impl<'a> BoundPythonArchive<'a> {
    pub fn identities(&self) -> &PythonIdentityPlan {
        &self.source.identities
    }

    pub fn native_session(&self) -> SessionId {
        SessionId(self.source.identities.session.candidate_uuid)
    }

    /// Detached session-owned metadata for atomic native import.
    /// Event payloads are intentionally not duplicated here.
    pub fn provenance(&self) -> SessionProvenance {
        let identities = &self.source.identities;
        SessionProvenance {
            source: ExternalSessionSource::PythonSessionArchive,
            external_session_id: identities.session.source.clone(),
            external_branches: identities
                .branches
                .iter()
                .map(|id| (id.candidate_uuid, id.source.clone()))
                .collect(),
            external_events: identities
                .events
                .iter()
                .map(|id| {
                    let time = &self.source.event_times[&id.source];
                    (
                        id.candidate_uuid,
                        ExternalEventProvenance {
                            external_event_id: id.source.clone(),
                            occurred_at_iso8601: time.source_iso8601.clone(),
                            occurred_at_unix_us: time.unix_microseconds,
                        },
                    )
                })
                .collect(),
            observer_bindings: self.observers.clone(),
        }
    }

    /// Stage the verified Python binary closure in the canonical content-addressed
    /// AssetStore. Files are deduplicated; no session is published. Failed later
    /// Timeline transactions can leave only harmless unreferenced assets.
    pub fn stage_assets(
        &self,
        destination: &crate::timeline::storage::assets::TimelineAssetStore,
    ) -> Result<BTreeMap<String, crate::timeline::domain::TimelineAssetRef>, PythonArchiveError>
    {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        use std::io::Cursor;
        let mut uploaded = BTreeMap::new();
        for asset in &self.source.envelope.assets {
            let data = STANDARD
                .decode(&asset.base64)
                .map_err(|_| PythonArchiveError::Invalid("verified asset could not be decoded"))?;
            let source_size = data.len() as u64;
            let reference = destination
                .import(&asset.media_type, Cursor::new(data))
                .map_err(|_| PythonArchiveError::Invalid("asset staging failed"))?;
            if asset.asset_id.strip_prefix("sha256:") != Some(reference.digest.as_str())
                || asset.media_type != reference.media_type
                || reference.size != source_size
            {
                return Err(PythonArchiveError::Invalid(
                    "staged asset identity mismatch",
                ));
            }
            if uploaded.insert(asset.asset_id.clone(), reference).is_some() {
                return Err(PythonArchiveError::Invalid("duplicate staged binary"));
            }
        }
        Ok(uploaded)
    }
}

impl InspectedPythonArchive {
    /// Opt in to the canonical Python catalog, including virtual cartridge witnesses.
    /// Only actual CharacterIds appear in the native provenance binding.
    pub fn bind_canonical_memory<'a>(
        &'a self,
        destination: &TimelineStore,
    ) -> Result<BoundPythonArchive<'a>, PythonArchiveError> {
        let observers = super::cartridges::canonical_observers(self)?;
        self.check_memory(destination, &observers, true)
            .map(|(bound, _)| bound)
    }

    /// Bind every Python observer explicitly to one Rust character. No guessed
    /// aliases, missing observers, or two source characters sharing one target.
    pub fn bind_memory<'a>(
        &'a self,
        destination: &TimelineStore,
        observers: &BTreeMap<String, CharacterId>,
    ) -> Result<BoundPythonArchive<'a>, PythonArchiveError> {
        self.check_memory(destination, observers, false)
            .map(|(bound, _)| bound)
    }

    // Only the current snapshot can prove a replay. Never cache that decision
    // on a binding that may outlive this snapshot or be used with another store.
    pub(super) fn check_memory<'a>(
        &'a self,
        destination: &TimelineStore,
        observers: &BTreeMap<String, CharacterId>,
        canonical: bool,
    ) -> Result<(BoundPythonArchive<'a>, bool), PythonArchiveError> {
        let bound = bind(self, observers, canonical)?;
        let existing = destination.persisted_branches();
        let session = bound.native_session();
        let replay = destination.session_provenance(session).is_some();
        let unrelated = existing
            .iter()
            .filter(|branch| !replay || branch.info.session_id != session);
        self.identities
            .ensure_unoccupied(unrelated.flat_map(|branch| {
                [branch.info.session_id.0, branch.info.id.0]
                    .into_iter()
                    .chain(branch.events.iter().map(|fact| fact.draft.id.0))
            }))?;
        if replay
            && !bound
                .prepare_canonical()?
                .matches_session(destination, &existing)
        {
            return Err(PythonArchiveError::Invalid(
                "Python session differs from existing import",
            ));
        }
        Ok((bound, replay))
    }

    /// Reopen/snapshot validation is read-only. The final SQLite transaction
    /// must revalidate the bound identities to avoid a time-of-check race.
    #[cfg(feature = "sqlite-system")]
    pub fn bind_sqlite<'a>(
        &'a self,
        destination: &SqliteTimelineRepository,
        observers: &BTreeMap<String, CharacterId>,
    ) -> Result<BoundPythonArchive<'a>, PythonArchiveError> {
        self.check_sqlite_mode(destination, observers, false)
            .map(|(bound, _)| bound)
    }

    #[cfg(all(feature = "sqlite-system", test))]
    pub(super) fn check_sqlite<'a>(
        &'a self,
        destination: &SqliteTimelineRepository,
        observers: &BTreeMap<String, CharacterId>,
    ) -> Result<(BoundPythonArchive<'a>, bool), PythonArchiveError> {
        // The staging reopen check receives only the persisted character bindings.
        // A reduced set can match only an exact canonical import with cartridges.
        let canonical = self
            .identities
            .observer_ids
            .iter()
            .any(|key| super::cartridges::valid_id(key) && !observers.contains_key(key));
        let checked = self.check_sqlite_mode(destination, observers, canonical)?;
        if canonical && !checked.1 {
            return Err(PythonArchiveError::Invalid(
                "missing canonical import on reopen",
            ));
        }
        Ok(checked)
    }

    #[cfg(feature = "sqlite-system")]
    pub(super) fn check_sqlite_mode<'a>(
        &'a self,
        destination: &SqliteTimelineRepository,
        observers: &BTreeMap<String, CharacterId>,
        canonical: bool,
    ) -> Result<(BoundPythonArchive<'a>, bool), PythonArchiveError> {
        let snapshot = destination
            .archive_snapshot()
            .map_err(|_| PythonArchiveError::Invalid("destination SQLite snapshot unavailable"))?;
        self.check_memory(&snapshot, observers, canonical)
    }
}

fn bind<'a>(
    source: &'a InspectedPythonArchive,
    observers: &BTreeMap<String, CharacterId>,
    canonical: bool,
) -> Result<BoundPythonArchive<'a>, PythonArchiveError> {
    // The public plan is inspectable and editable by callers. Authority stays
    // with the validated document, including the original sub-millisecond time.
    let (identities, times) = super::source_metadata(&source.envelope)?;
    if identities != source.identities || times != source.event_times {
        return Err(PythonArchiveError::Invalid(
            "Python inspection plan changed",
        ));
    }
    let declared = source
        .identities
        .observer_ids
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>();
    if canonical {
        if super::cartridges::canonical_observers(source)? != *observers {
            return Err(PythonArchiveError::Invalid(
                "canonical observer binding changed",
            ));
        }
    } else if observers.keys().cloned().collect::<BTreeSet<_>>() != declared {
        return Err(PythonArchiveError::Invalid(
            "Python observers require an exact explicit binding",
        ));
    }
    if observers.values().copied().collect::<HashSet<_>>().len() != observers.len() {
        return Err(PythonArchiveError::Invalid(
            "multiple Python observers mapped to one character",
        ));
    }
    for event in &source.envelope.events {
        if matches!(
            event.kind.as_str(),
            "CharacterMessage" | "CharacterObservation" | "CharacterJoined" | "CharacterLeft"
        ) && !event.actor_id.as_ref().is_some_and(|actor| {
            observers.contains_key(actor) || (canonical && declared.contains(actor))
        }) {
            return Err(PythonArchiveError::Invalid(
                "character event actor requires an explicit binding",
            ));
        }
        if event.kind == "PlayerMessage"
            && !matches!(event.actor_id.as_deref(), Some("Player" | "player"))
        {
            return Err(PythonArchiveError::Invalid(
                "Python player actor has unsupported identity",
            ));
        }
    }
    Ok(BoundPythonArchive {
        source,
        observers: observers.clone(),
        canonical,
    })
}
