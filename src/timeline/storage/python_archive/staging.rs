use super::BoundPythonArchive;
use crate::{
    settings::SettingsInstanceLease,
    timeline::{
        domain::BranchId,
        selection::TimelineSelectionRepository,
        storage::{
            SqliteTimelineRepository,
            archive::{export_memory, export_sqlite},
            assets::{DESKTOP_ASSET_LIMIT, TimelineAssetStore},
        },
    },
};
use serde_json::{Value, json};
use std::{collections::HashSet, error::Error, fs, io, path::Path};

/// Only for an isolated, disposable stage. Never merge with an existing Timeline.
/// The caller must discard the entire stage if any migration step fails.
pub fn require_fresh_timeline(root: &Path) -> io::Result<()> {
    if !root.is_absolute() || !fs::symlink_metadata(root)?.is_dir() {
        return Err(io::Error::other("Expected an absolute staged directory"));
    }
    for name in [
        "timeline.sqlite3",
        "timeline.sqlite3-wal",
        "timeline.sqlite3-shm",
        "timeline.sqlite3-journal",
        "TimelineAssets",
    ] {
        match fs::symlink_metadata(root.join(name)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
            Ok(_) => return Err(io::Error::other("Stage already contains Timeline data")),
        }
    }
    Ok(())
}

impl BoundPythonArchive<'_> {
    /// Select by external branch identity, never by serialization order.
    pub fn stage_profile(
        &self,
        root: &Path,
        branch: Option<&str>,
    ) -> Result<Value, Box<dyn Error>> {
        self.stage_profile_with_extras(root, branch, &[])
    }

    /// The receiver owns the sole active selection. Extras retain every branch.
    pub fn stage_profile_with_extras(
        &self,
        root: &Path,
        branch: Option<&str>,
        extras: &[Self],
    ) -> Result<Value, Box<dyn Error>> {
        let source = self.source;
        let branches = &source.identities.branches;
        let chosen = match (branch, branches.as_slice()) {
            (None, [only]) => only,
            (None, _) => return Err("Multiple branches require --branch SOURCE_ID".into()),
            (Some(id), _) => branches
                .iter()
                .find(|b| b.source == id)
                .ok_or("Unknown branch")?,
        };
        let archives = std::iter::once(self).chain(extras);
        let mut occupied = HashSet::new();
        let mut observers = HashSet::new();
        let mut receipts = 0;
        let mut events = 0;
        let mut branch_count = 0;
        let mut disclosures = 0;
        let mut attachments = 0;
        for archive in archives.clone() {
            let input = archive.source;
            let ids = &input.identities;
            for id in std::iter::once(&ids.session)
                .chain(&ids.branches)
                .chain(&ids.events)
            {
                if !occupied.insert(id.candidate_uuid) {
                    return Err("Duplicate session or colliding native Timeline identity".into());
                }
            }
            if input.asset_sizes().any(|size| size > DESKTOP_ASSET_LIMIT) {
                return Err("Attachment exceeds desktop limit".into());
            }
            receipts += archive.prepare_canonical()?.receipt_count();
            events += input.event_count();
            branch_count += ids.branches.len();
            disclosures += input.disclosure_sites().len();
            attachments += input.asset_sizes().len();
            observers.extend(archive.observers.keys());
        }
        drop(occupied);
        require_fresh_timeline(root)?;
        let root = root.canonicalize()?;
        let _lease = SettingsInstanceLease::acquire(&root)?;
        require_fresh_timeline(&root)?;
        let database = root.join("timeline.sqlite3");
        let directory = root.join("TimelineAssets");
        fs::File::create_new(&database)?;
        fs::create_dir(&directory)?;
        let assets = TimelineAssetStore::new(&directory, DESKTOP_ASSET_LIMIT)?;
        let mut repo = SqliteTimelineRepository::open(&database)?;
        let mut expected = Vec::with_capacity(extras.len() + 1);
        // Selection is explicit. Install the heaviest session last so that small
        // imports do not repeatedly decode a large unrelated SQLite timeline.
        let mut ordered = archives.clone().collect::<Vec<_>>();
        ordered.sort_by_key(|archive| archive.source.event_count());
        for archive in &ordered {
            let session = archive.import_sqlite(&mut repo, &assets)?;
            expected.push((session, export_sqlite(&repo, session, &assets)?));
        }
        let selected = repo.select_branch(BranchId(chosen.candidate_uuid), None)?;
        drop(repo);
        let reopened = SqliteTimelineRepository::open(&database)?;
        if reopened.selection()? != Some(selected) {
            return Err("Active selection changed after reopening staged SQLite".into());
        }
        let snapshot = reopened.archive_snapshot()?;
        for (archive, (session, bytes)) in ordered.into_iter().zip(expected) {
            let (_, replay) =
                archive
                    .source
                    .check_memory(&snapshot, &archive.observers, archive.canonical)?;
            if !replay || export_memory(&snapshot, session, &assets)? != bytes {
                return Err("Timeline changed after reopening staged SQLite".into());
            }
        }
        Ok(json!({
            "session_id": source.identities.session.candidate_uuid,
            "branch_id": chosen.candidate_uuid,
            "sessions": extras.len() + 1,
            "branches": branch_count,
            "events": events,
            "receipts": receipts,
            "observers": observers.len(),
            "disclosures": disclosures,
            "attachments": attachments,
            "sqlite_replay_verified": true,
            "profile_ready": true,
            "activation_allowed": false
        }))
    }
}
