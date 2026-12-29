//! Offline staging only. No live Core or previously selected gameplay database.
use super::{OwnerReport, Projection, project};
use crate::{
    character::{
        CharacterId,
        portable_access::{import_portable_snapshot, read_portable_snapshot},
    },
    memory::{MAX_MEMORY_EDIT_CHANGES, MemoryCommand},
    settings::SettingsInstanceLease,
    timeline::{
        SessionTimeline,
        domain::{BranchId, TimelineRepository},
        selection::TimelineSelectionRepository,
        storage::{
            PythonHardcoreImport, SqliteTimelineRepository, python_archive::is_cartridge_owner,
        },
    },
};
use chrono::FixedOffset;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fs,
    io::Write,
    path::Path,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Target {
    Native(uuid::Uuid, CharacterId),
    Retired(String),
    Cartridge(String),
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Native(_, id) => write!(f, "{id}"),
            Self::Retired(_) => f.write_str("retired actor"),
            Self::Cartridge(_) => f.write_str("cartridge"),
        }
    }
}

fn install(
    timeline: &mut SessionTimeline,
    id: CharacterId,
    data: &Projection,
    stats: &mut OwnerReport,
) -> Result<()> {
    let mut snapshot = read_portable_snapshot(timeline, id)?;
    let mut variables = data.variables.clone();
    for records in data
        .records
        .chunks(MAX_MEMORY_EDIT_CHANGES)
        .chain(data.records.is_empty().then_some(&[][..]))
    {
        let changes = records
            .iter()
            .cloned()
            .map(|record| MemoryCommand::ImportRecord { record })
            .collect::<Vec<_>>();
        let result = import_portable_snapshot(
            timeline,
            id,
            &snapshot,
            &changes,
            &std::mem::take(&mut variables),
        )?;
        stats.added_memories += result.applied_memories;
        stats.added_variables += result.applied_variables;
        snapshot = result.snapshot;
    }
    Ok(())
}

fn verify(timeline: &SessionTimeline, id: CharacterId, data: &Projection) -> Result<()> {
    let snapshot = read_portable_snapshot(timeline, id)?;
    let actual = snapshot
        .memory
        .records()
        .iter()
        .map(|r| (r.id, r))
        .collect::<BTreeMap<_, _>>();
    if data.records.iter().any(|r| actual.get(&r.id) != Some(&r))
        || data
            .variables
            .iter()
            .any(|(k, v)| snapshot.variables.values().get(k) != Some(v))
    {
        return Err("Scoped knowledge changed on reopen".into());
    }
    Ok(())
}

// The runtime has no writable CharacterHandle for a past life or cartridge.
// Preserve those records by source owner without activating them in another context.
fn retain_private(root: &Path, records: &BTreeMap<String, &Projection>) -> Result<()> {
    if records.is_empty() {
        return Ok(());
    }
    let path = root.join("python-private-knowledge-v1.json");
    let mut out = fs::File::create_new(&path)?;
    serde_json::to_writer(&mut out, &records)?;
    out.flush()?;
    out.sync_all()?;
    drop(out);
    let restored: BTreeMap<String, Projection> = serde_json::from_slice(&fs::read(path)?)?;
    if restored.len() != records.len() || records.iter().any(|(k, v)| restored.get(k) != Some(*v)) {
        return Err("Private knowledge changed on reopen".into());
    }
    Ok(())
}

/// Import on the disposable stage before marking any branch as a protected run.
/// Every native owner is verified against the source session and the fresh branch.
pub fn import_scoped(
    root: &Path,
    db: &Path,
    offset: FixedOffset,
    sandbox: BranchId,
    hardcore: &[&PythonHardcoreImport],
    cartridges: &BTreeSet<String>,
) -> Result<Value> {
    let _lease = SettingsInstanceLease::acquire(root)?;
    let path = root.join("timeline.sqlite3");
    if !fs::symlink_metadata(&path)?.is_file() {
        return Err("Expected staged timeline".into());
    }
    let mut repo = SqliteTimelineRepository::open(&path)?;
    let original = repo.selection()?.ok_or("Missing staged selection")?;
    let mut owners = BTreeMap::new();
    let mut archive_meta = BTreeMap::new();
    for id in CharacterId::ALL {
        owners.insert(id.as_str().to_owned(), Target::Native(sandbox.0, id));
    }
    let mut scopes = BTreeSet::from([sandbox.0]);
    for plan in hardcore {
        let [b] = plan.archive.identities.branches.as_slice() else {
            return Err("Ambiguous Hardcore branch".into());
        };
        let branch = BranchId(b.candidate_uuid);
        if !scopes.insert(branch.0) {
            return Err("Overlapping profile scopes".into());
        }
        let session = repo.branch(branch)?.session_id;
        for (key, actor) in &plan.owners {
            if actor.session_id != session {
                return Err("Incorrect actor session".into());
            }
            let target = if actor.current {
                Target::Native(branch.0, actor.template)
            } else {
                archive_meta.insert(key.clone(),json!({"session_id":session.0,"actor_id":actor.actor_id,"epoch":actor.epoch,"template":actor.template}));
                Target::Retired(key.clone())
            };
            if owners.insert(key.clone(), target).is_some() {
                return Err("Repeated actor owner".into());
            }
        }
    }
    for key in cartridges {
        if !is_cartridge_owner(key)
            || owners
                .insert(key.clone(), Target::Cartridge(key.clone()))
                .is_some()
        {
            return Err("Invalid cartridge binding".into());
        }
    }
    let (world, mut report) = project(db, offset, &owners)?;
    let mut native = BTreeMap::<uuid::Uuid, Vec<(CharacterId, &Projection)>>::new();
    let mut retained = BTreeMap::new();
    for (target, data) in &world {
        match target {
            Target::Native(branch, id) => native.entry(*branch).or_default().push((*id, data)),
            Target::Retired(key) | Target::Cartridge(key) => {
                retained.insert(key.clone(), data);
            }
        }
    }
    retain_private(root, &retained)?;
    // The full stage has already been replayed. Reopen this selected session
    // directly, without replaying unrelated sessions for each knowledge owner.
    let open = |branch| {
        let store = SqliteTimelineRepository::open(&path)?;
        let session = store.branch(branch)?.session_id;
        SessionTimeline::open_workspace(store, session, branch)
    };
    let mut current = original;
    for (branch, entries) in native {
        if current.branch_id.0 != branch {
            current = repo.select_branch(BranchId(branch), Some(current))?;
        }
        let mut timeline = open(current.branch_id)?;
        if timeline.selection() != current {
            return Err("Wrong knowledge destination".into());
        }
        for (id, data) in &entries {
            let stats = report
                .owners
                .get_mut(&Target::Native(branch, *id))
                .ok_or("Unknown knowledge scope")?;
            install(&mut timeline, *id, data, stats)?;
        }
        drop(timeline);
        let reopened = open(current.branch_id)?;
        if reopened.selection() != current {
            return Err("Changed knowledge destination".into());
        }
        for (id, data) in entries {
            verify(&reopened, id, data)?;
        }
    }
    if current.branch_id != original.branch_id {
        repo.select_branch(original.branch_id, Some(current))?;
    }
    let mut normal = BTreeMap::new();
    let mut actors = BTreeMap::new();
    let mut archived = BTreeMap::new();
    for (key, target) in owners {
        let Some(stats) = report.owners.remove(&target) else {
            continue;
        };
        match target {
            Target::Native(branch, id) if branch == sandbox.0 => {
                normal.insert(id, stats);
            }
            Target::Native(branch, id) => {
                actors.insert(key, json!({"branch_id":branch,"character":id,"data":stats}));
            }
            _ => {
                archived.insert(key, stats);
            }
        }
    }
    Ok(
        json!({"offset_seconds":report.offset_seconds,"system_variables":report.system_variables,
        "auxiliary_memory_rows":report.auxiliary_memory_rows,"owners":normal,"hardcore":actors,
        "archived_owners":archived,"retired_epochs":archive_meta,"private_archive_verified":!retained.is_empty()}),
    )
}
