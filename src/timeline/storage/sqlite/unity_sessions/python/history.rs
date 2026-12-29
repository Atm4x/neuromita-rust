//! Offline history only. No Unity snapshots or live session transitions.
use super::super::{
    Connection, EventKind, SessionId, TimelineError, TimelineSelection, TimelineStore,
    ensure_ready, hardcore_run, instances, memory, read_selection,
};
use super::{
    Actor, BranchId, CharacterId, Result, Selection, SqliteTimelineRepository, epochs,
    inspect_python_archive, invalid, select_branch_in_transaction, validated_actors,
};
use crate::timeline::storage::python_archive::InspectedPythonArchive;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PythonHardcoreOwner {
    pub session_id: SessionId,
    pub actor_id: String,
    pub template: CharacterId,
    pub epoch: u64,
    pub current: bool,
}

pub struct PythonHardcoreImport {
    pub archive: InspectedPythonArchive,
    /// Exact projected keys for archive.bind_memory().
    pub bindings: BTreeMap<String, CharacterId>,
    /// Original Python keys, including retired and still empty generations.
    pub owners: BTreeMap<String, PythonHardcoreOwner>,
    session: SessionId,
    branch: BranchId,
    actors: BTreeMap<String, CharacterId>,
    verified_bindings: BTreeMap<String, CharacterId>,
    resets: Vec<epochs::Reset>,
    ended: String,
}

fn read_policy(db: &Connection, source: &InspectedPythonArchive) -> Result<Option<Selection>> {
    let session = source.external_session_id();
    let tables = db.query(
        "SELECT name FROM sqlite_schema WHERE type='table' AND name IN
         ('timeline_unity_hardcore','timeline_unity_actor_memory','timeline_unity_actor_deaths')",
        &[],
    )?;
    let has = |name: &str| tables.iter().any(|row| row[0] == name);
    let mut policy = Vec::new();
    if has("timeline_unity_hardcore") {
        policy = db.query(
            "SELECT ended_event_id, ended_event_id IS NULL FROM timeline_unity_hardcore
             WHERE session_id=?",
            &[session],
        )?;
    }
    let mut actors = Vec::new();
    if has("timeline_unity_actor_memory") {
        for row in db.query(
            "SELECT actor_id,template_id,epoch,pending_death_id IS NULL
             FROM timeline_unity_actor_memory WHERE session_id=? ORDER BY actor_id",
            &[session],
        )? {
            if row[3] != "1" {
                return Err("Uncommitted Python actor death".into());
            }
            actors.push(Actor {
                actor_id: row[0].clone(),
                template_id: row[1].clone(),
                epoch: row[2].parse()?,
            });
        }
    }
    let mut deaths = Vec::new();
    let mut ids = BTreeSet::new();
    if has("timeline_unity_actor_deaths") {
        for row in db.query(
            "SELECT actor_id,death_id,previous_epoch,reset_event_id
             FROM timeline_unity_actor_deaths WHERE session_id=?",
            &[session],
        )? {
            if row[3].is_empty() || !ids.insert(row[1].clone()) {
                return Err("Missing or repeated Python death receipt".into());
            }
            deaths.push(epochs::Death {
                actor_id: row[0].clone(),
                death_id: row[1].clone(),
                previous_epoch: row[2].parse()?,
                reset_event_id: row[3].clone(),
            });
        }
    }
    let ended_event_id = match policy.as_slice() {
        [] if actors.is_empty() && deaths.is_empty() => {
            if source
                .identities
                .observer_ids
                .iter()
                .any(|k| k.starts_with("hc_actor_"))
            {
                return Err("Missing Python Hardcore ownership".into());
            }
            return Ok(None);
        }
        [] if !has("timeline_unity_hardcore") => Value::Null,
        [row] if row[1] == "1" => Value::Null,
        [row] if !row[0].trim().is_empty() => Value::String(row[0].clone()),
        _ => return Err("Ambiguous Python Hardcore policy".into()),
    };
    let [branch] = source.identities.branches.as_slice() else {
        return Err("Expected one branch per Python Hardcore session".into());
    };
    Ok(Some(Selection {
        session_id: session.to_owned(),
        branch_id: branch.source.clone(),
        head: source.event_count() as u64,
        mode: "hardcore".into(),
        ended_event_id,
        actors,
        deaths,
    }))
}

impl SqliteTimelineRepository {
    /// Inspect every archive against the same offline world. None means Sandbox.
    pub fn prepare_python_hardcore(
        source: &InspectedPythonArchive,
        world_db: &Path,
    ) -> Result<Option<PythonHardcoreImport>> {
        if !fs::symlink_metadata(world_db)?.is_file() {
            return Err("Expected an offline world database file".into());
        }
        let db = Connection::open_read_only(world_db)?;
        db.exec("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; BEGIN")?;
        let selection = read_policy(&db, source)?;
        db.exec("COMMIT")?;
        selection.map(|s| project(source, s)).transpose()
    }

    /// Finalize a disposable stage after importing knowledge. Both selections
    /// and all actor bindings belong to the same SQLite transaction.
    pub fn register_python_hardcore(
        &mut self,
        plans: &[&PythonHardcoreImport],
        sandbox: BranchId,
        original: BranchId,
    ) -> Result<TimelineSelection> {
        Ok(self.with_write(|db, store| {
            ensure_ready(db)?;
            let previous = read_selection(db)?;
            for plan in plans {
                plan.install(db, store)?;
            }
            let sandbox_session = store.branch(sandbox)?.session_id;
            if hardcore_run(db, sandbox_session)?.is_some()
                || store.session_provenance(sandbox_session).is_some_and(|p| {
                    p.observer_bindings
                        .keys()
                        .any(|key| key.starts_with("hc_actor_"))
                })
            {
                return Err(invalid("Expected an explicit Sandbox branch"));
            }
            if original != sandbox && !plans.iter().any(|plan| plan.branch == original) {
                return Err(invalid(
                    "Original Sandbox must be the explicit Sandbox branch",
                ));
            }
            super::super::super::views::remember_sandbox(db, sandbox)?;
            select_branch_in_transaction(db, original, previous)
        })?)
    }
}

fn project(source: &InspectedPythonArchive, selection: Selection) -> Result<PythonHardcoreImport> {
    let plan = &source.identities;
    let session = SessionId(plan.session.candidate_uuid);
    let current = selection
        .actors
        .iter()
        .map(|a| (a.actor_id.as_str(), a.epoch))
        .collect::<BTreeMap<_, _>>();
    let owners = epochs::generations(&selection)?
        .into_iter()
        .map(|(key, g)| {
            let owner = PythonHardcoreOwner {
                session_id: session,
                current: current[g.actor.as_str()] == g.epoch,
                actor_id: g.actor,
                template: g.template,
                epoch: g.epoch,
            };
            (key, owner)
        })
        .collect::<BTreeMap<_, _>>();
    let mut bindings = BTreeMap::new();
    for key in &plan.observer_ids {
        let owner = owners.get(key).ok_or("Unverified Hardcore observer")?;
        bindings.insert(key.clone(), owner.template);
    }
    let mut document: Value = serde_json::from_slice(&source.to_python_json()?)?;
    for event in document["events"].as_array().ok_or("Missing events")? {
        if event["payload"]["snapshot_owner"] == "unity"
            || event["payload"].get("hardcore_death_id").is_some()
            || (event["kind"] == "CharacterContextReset"
                && (selection.deaths.is_empty() || !event["actor_id"].is_null()))
        {
            return Err("Unexpected Unity snapshot or unverified Hardcore reset".into());
        }
    }
    let resets = epochs::project(&selection, &mut document, plan, &mut bindings)?;
    let actors = validated_actors(&selection, &bindings)?;
    if actors.values().collect::<BTreeSet<_>>().len() != actors.len() {
        return Err("Shared Hardcore templates require separate private journals".into());
    }
    let archive = inspect_python_archive(&serde_json::to_vec(&document)?)?;
    let ids = &archive.identities;
    if ids.session != plan.session
        || ids.branches != plan.branches
        || ids.events != plan.events
        || archive.event_times != source.event_times
        || !bindings.keys().eq(ids.observer_ids.iter())
    {
        return Err("Python Hardcore archive identities changed".into());
    }
    // A history-only import must never claim Unity's single open run.
    let ended = selection
        .ended_event_id
        .as_str()
        .map_or_else(|| format!("python-history:{}", session.0), str::to_owned);
    Ok(PythonHardcoreImport {
        session,
        branch: BranchId(ids.branches[0].candidate_uuid),
        archive,
        verified_bindings: bindings.clone(),
        bindings,
        owners,
        actors,
        resets,
        ended,
    })
}

impl PythonHardcoreImport {
    fn install(
        &self,
        db: &Connection,
        store: &TimelineStore,
    ) -> std::result::Result<(), TimelineError> {
        let mismatch = || invalid("Unexpected imported Hardcore session");
        let bound = self
            .archive
            .bind_memory(&TimelineStore::new(), &self.bindings)
            .map_err(|_| mismatch())?;
        if self.bindings != self.verified_bindings
            || bound.native_session() != self.session
            || store.branch(self.branch)?.session_id != self.session
            || store.session_provenance(self.session) != Some(&bound.provenance())
        {
            return Err(mismatch());
        }
        let world = store.world(self.branch)?;
        let (history, knowledge) = world
            .split_at_checked(self.archive.event_count())
            .ok_or_else(mismatch)?;
        let receipts = bound
            .prepare_canonical()
            .and_then(|canonical| canonical.into_private_receipts())
            .map_err(|_| mismatch())?;
        if !history
            .iter()
            .eq(receipts.iter().flat_map(|(_, r)| r.result()))
            || knowledge.iter().any(|fact| {
                let draft = &fact.draft;
                !matches!(
                    draft.kind,
                    EventKind::CharacterMemoryChanged | EventKind::CharacterVariablesChanged
                ) || draft.observers.len() != 1
                    || !self.actors.values().any(|id| draft.observers.contains(id))
            })
        {
            return Err(mismatch());
        }
        db.write(
            "INSERT INTO timeline_unity_hardcore_runs(session_id,branch_id,ended_event_id)
             VALUES(?,?,?)",
            &[
                &self.session.0.to_string(),
                &self.branch.0.to_string(),
                &self.ended,
            ],
        )?;
        for (actor, template) in &self.actors {
            instances::bind(db, self.session, actor, *template)?;
        }
        for reset in &self.resets {
            reset.install(db, self.session, self.branch)?;
        }
        memory::validate(db, self.session, self.branch)
    }
}
