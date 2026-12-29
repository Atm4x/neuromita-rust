//! Import one offline Python world into the currently selected staging timeline.
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use chrono::{DateTime, FixedOffset};
use rusqlite::{Connection, OpenFlags, Row};
use serde::Serialize;
use serde_json::Value;

use crate::{
    api::CharacterApi,
    character::CharacterId,
    memory::{
        LoreDate, MAX_MEMORY_EDIT_CHANGES, MemoryCommand, MemoryId, MemoryIsland, MemoryKind,
        MemoryOrigin, MemoryPriority, MemoryRecord, MemoryState,
    },
    timeline::character_projection::validate_character_variables,
};

mod scoped;
pub use scoped::import_scoped;

#[derive(Debug, Serialize)]
pub struct ImportReport<K = CharacterId> {
    pub offset_seconds: i32,
    pub owners: BTreeMap<K, OwnerReport>,
    pub system_variables: usize,
    pub auxiliary_memory_rows: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct OwnerReport {
    pub memories: usize,
    pub variables: usize,
    pub added_memories: usize,
    pub added_variables: usize,
    pub excluded_core_variables: BTreeSet<String>,
    pub identities: BTreeMap<u64, MemoryId>,
}

#[derive(Default, Serialize, serde::Deserialize, PartialEq)]
struct Projection {
    records: Vec<MemoryRecord>,
    variables: BTreeMap<String, Value>,
}

type World<K> = BTreeMap<K, Projection>;

fn owner<K: Clone>(source: &str, owners: &BTreeMap<String, K>) -> Result<K, String> {
    owners
        .get(source)
        .cloned()
        .ok_or_else(|| "unmapped Python knowledge owner".to_owned())
}

// An eternal ID belongs to one character in one world. The staging profile is
// dedicated to that world. Vacuuming or moving the source must not change IDs.
fn memory_id(source: &str, eternal: u64) -> MemoryId {
    use ring::digest::{Context, SHA256};
    let mut hash = Context::new(&SHA256);
    hash.update(b"neuromita/python-world/memory/v1\0");
    hash.update(source.as_bytes());
    hash.update(&eternal.to_be_bytes());
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&hash.finish().as_ref()[..16]);
    bytes[6] = (bytes[6] & 15) | 0x80;
    bytes[8] = (bytes[8] & 63) | 0x80;
    MemoryId(uuid::Uuid::from_bytes(bytes))
}

fn read_record(
    row: &Row<'_>,
    id: MemoryId,
    offset: FixedOffset,
    anchor: Option<u64>,
) -> Result<MemoryRecord, String> {
    let priority = match row
        .get::<_, String>("priority")
        .map_err(sql)?
        .to_ascii_lowercase()
        .as_str()
    {
        "low" => MemoryPriority::Low,
        "normal" => MemoryPriority::Normal,
        "high" => MemoryPriority::High,
        "critical" => MemoryPriority::Critical,
        _ => return Err("unknown memory priority".into()),
    };
    let mut record =
        MemoryRecord::fact(id, priority, row.get::<_, String>("content").map_err(sql)?);
    let kind = row
        .get::<_, String>("type")
        .map_err(sql)?
        .to_ascii_lowercase();
    record.kind = match kind.as_str() {
        "fact" => MemoryKind::Fact,
        "seed_lore" => MemoryKind::RagOnly,
        other => {
            let island = other
                .strip_prefix("island:")
                .ok_or("unsupported memory type")?;
            MemoryKind::Island(
                serde_json::from_value::<MemoryIsland>(Value::String(island.into()))
                    .map_err(|_| "unknown island")?,
            )
        }
    };
    let deleted = row.get::<_, u8>("is_deleted").map_err(sql)?;
    let forgotten = row.get::<_, u8>("forgotten").map_err(sql)?;
    record.state = match (deleted, forgotten) {
        (1, 0 | 1) => MemoryState::Deleted,
        (0, 0) => MemoryState::Active,
        // Python flags seed lore as forgotten to keep it out of ordinary prompts.
        (0, 1) if record.kind == MemoryKind::RagOnly => MemoryState::Active,
        (0, 1) => MemoryState::Forgotten,
        _ => return Err("invalid memory flags".into()),
    };
    if let Some(days) = row.get::<_, Option<u16>>("age").map_err(sql)? {
        record.lore_date = Some(LoreDate {
            world_start_unix_ms: anchor.ok_or("missing lore world anchor")?,
            days_before_start: days,
        });
    }
    let raw = row.get::<_, Option<String>>("date_created").map_err(sql)?;
    record.origin = Some(MemoryOrigin::from_python(
        raw.as_deref(),
        offset,
        u64::try_from(row.get::<_, i64>("id").map_err(sql)?).map_err(|_| "negative memory id")?,
        u64::try_from(row.get::<_, i64>("accesses").map_err(sql)?)
            .map_err(|_| "negative memory access count")?,
    )?);
    if let Some(json) = row.get::<_, Option<String>>("names").map_err(sql)? {
        record.entities = serde_json::from_str(&json).map_err(|_| "invalid memory entities")?;
    }
    if !record.is_valid() {
        return Err("invalid native memory".into());
    }
    Ok(record)
}

fn sql(error: rusqlite::Error) -> String {
    format!("Python knowledge database: {error}")
}

fn project<K: Ord + Clone + std::fmt::Display>(
    path: &Path,
    offset: FixedOffset,
    owners: &BTreeMap<String, K>,
) -> Result<(World<K>, ImportReport<K>), String> {
    if owners.contains_key("_system")
        || owners.values().collect::<BTreeSet<_>>().len() != owners.len()
    {
        return Err("knowledge owner mapping must be one-to-one and exclude _system".into());
    }
    let mut db =
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(sql)?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")
        .map_err(sql)?;
    let tx = db.transaction().map_err(sql)?;
    let mut world = World::new();
    let mut report = ImportReport {
        offset_seconds: offset.local_minus_utc(),
        owners: BTreeMap::new(),
        system_variables: 0,
        auxiliary_memory_rows: 0,
    };
    let mut anchor = None;
    let mut vars = tx
        .prepare("SELECT character_id,key,value FROM variables ORDER BY character_id,key")
        .map_err(sql)?;
    let mut rows = vars.query([]).map_err(sql)?;
    while let Some(row) = rows.next().map_err(sql)? {
        let source: String = row.get(0).map_err(sql)?;
        let key: String = row.get(1).map_err(sql)?;
        if source == "_system" {
            report.system_variables += 1;
            if key == "lore_world_anchor_utc_v1" {
                let raw: String = row.get(2).map_err(sql)?;
                let date = DateTime::parse_from_rfc3339(&raw).map_err(|_| "invalid lore anchor")?;
                anchor =
                    Some(u64::try_from(date.timestamp_millis()).map_err(|_| "invalid lore epoch")?);
            }
            continue;
        }
        let target = owner(&source, owners)?;
        let stats = report.owners.entry(target.clone()).or_default();
        if matches!(
            key.as_str(),
            "CHARACTER_ID"
                | "CURRENT_INPUT"
                | "ACCEPTED_REPLIES"
                | "attitude"
                | "boredom"
                | "stress"
        ) {
            stats.excluded_core_variables.insert(key);
            continue;
        }
        let raw: String = row.get(2).map_err(sql)?;
        let value = serde_json::from_str(&raw)
            .map_err(|_| format!("invalid JSON variable for {target}"))?;
        if world
            .entry(target.clone())
            .or_default()
            .variables
            .insert(key, value)
            .is_some()
        {
            return Err(format!("duplicate variable for {target}"));
        }
        stats.variables += 1;
    }
    for (target, data) in &world {
        validate_character_variables(&data.variables).map_err(|e| format!("{target}: {e}"))?;
    }
    let schema = tx.prepare("SELECT * FROM memories LIMIT 0").map_err(sql)?;
    let column = |name: &str, absent: &str| {
        if schema.column_index(name).is_ok() {
            name.to_owned()
        } else {
            absent.to_owned()
        }
    };
    let auxiliary = [
        "embedding",
        "embedding_id",
        "tags",
        "participants",
        "last_accessed",
    ]
    .map(|name| format!("{} IS NOT NULL", column(name, "NULL")))
    .join(" OR ");
    let query = format!(
        "SELECT id,character_id,eternal_id,content,priority,type,date_created,is_deleted,
 {} AS forgotten, {} AS names, COALESCE({},0) AS accesses, {} AS age, ({auxiliary}) AS auxiliary
 FROM memories ORDER BY id",
        column("is_forgotten", "0"),
        column("entities", "NULL"),
        column("access_count", "0"),
        column("lore_age_days", "NULL")
    );
    let mut memories = tx.prepare(&query).map_err(sql)?;
    let mut rows = memories.query([]).map_err(sql)?;
    while let Some(row) = rows.next().map_err(sql)? {
        let source: String = row.get("character_id").map_err(sql)?;
        let target = owner(&source, owners)?;
        let eternal = u64::try_from(row.get::<_, i64>("eternal_id").map_err(sql)?)
            .map_err(|_| "negative eternal id")?;
        let stats = report.owners.entry(target.clone()).or_default();
        let id = memory_id(&source, eternal);
        if stats.identities.insert(eternal, id).is_some() {
            return Err(format!("duplicate memory {target}/{eternal}"));
        }
        let record =
            read_record(row, id, offset, anchor).map_err(|e| format!("{target}/{eternal}: {e}"))?;
        world.entry(target).or_default().records.push(record);
        stats.memories += 1;
        report.auxiliary_memory_rows += usize::from(row.get::<_, bool>("auxiliary").map_err(sql)?);
    }
    Ok((world, report))
}

/// Requires an exclusive, disposable Core already running on the staged profile.
/// Discard the stage on error. Each native batch commits independently.
/// Auxiliary columns (embeddings, tags, participants, last access) remain in Python.
pub async fn import_world_knowledge(
    world_db: &Path,
    offset: FixedOffset,
    owners: &BTreeMap<String, CharacterId>,
) -> Result<ImportReport, String> {
    let (world, mut report) = project(world_db, offset, owners)?;
    for (target, data) in world {
        let handle = CharacterApi::get(target).map_err(|e| e.to_string())?;
        let mut snapshot = handle
            .portable_snapshot()
            .await
            .map_err(|e| e.to_string())?;
        let stats = report.owners.get_mut(&target).expect("projected owner");
        let mut variables = data.variables.clone();
        for chunk in data
            .records
            .chunks(MAX_MEMORY_EDIT_CHANGES)
            .chain(data.records.is_empty().then_some(&[][..]))
        {
            let commands = chunk
                .iter()
                .cloned()
                .map(|record| MemoryCommand::ImportRecord { record })
                .collect();
            let result = handle
                .import_portable(snapshot, commands, std::mem::take(&mut variables))
                .await
                .map_err(|e| format!("{target}: {e}"))?;
            stats.added_memories += result.applied_memories;
            stats.added_variables += result.applied_variables;
            snapshot = result.snapshot;
        }
        let actual: BTreeMap<_, _> = snapshot
            .memory
            .records()
            .iter()
            .map(|r| (r.id, r))
            .collect();
        if data.records.iter().any(|r| actual.get(&r.id) != Some(&r))
            || data
                .variables
                .iter()
                .any(|(k, v)| snapshot.variables.values().get(k) != Some(v))
        {
            return Err(format!("knowledge verification failed for {target}"));
        }
    }
    Ok(report)
}

use crate::app::{ApplicationConfig, ApplicationLifecycle, RuntimeLimits};
use crate::generation::ResponseGenerator;
use std::{error::Error, num::NonZeroUsize};

pub fn offline_config(root: &Path) -> Result<ApplicationConfig, Box<dyn Error>> {
    let limit = NonZeroUsize::new(8).unwrap();
    let config = ApplicationConfig::persistent_unconfigured(
        ResponseGenerator::new([])?,
        RuntimeLimits {
            request_queue: limit,
            discovery_buffer: limit,
            character_commands: limit,
            presenter_updates: limit,
            retained_finished: limit,
        },
        "127.0.0.1:0".parse()?,
        root,
    )?;
    Ok(config)
}

/// Run after history staging, with the previous SQLite owner already closed.
pub async fn import(
    root: &Path,
    world_db: &Path,
    owners: &BTreeMap<String, CharacterId>,
    offset: FixedOffset,
) -> Result<Value, Box<dyn Error>> {
    let config = offline_config(root)?;
    let app = ApplicationLifecycle::start(config).await?;
    let result = import_world_knowledge(world_db, offset, owners).await;
    app.shutdown().await?;
    Ok(serde_json::to_value(result?)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::{
        domain::TimelineStore,
        selection::TimelineSelectionRepository,
        storage::{SqliteTimelineRepository, python_archive::inspect_python_archive},
    };
    use std::fs;

    fn fixture() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("knowledge-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        Connection::open(dir.join("world.db")).unwrap().execute_batch(r#"
 CREATE TABLE variables(character_id TEXT,key TEXT,value TEXT);
 INSERT INTO variables VALUES ('A','note','{"who":"雪"}'),('B','note','false'),('_system','_embeddings_migrated','1'),('A','attitude','30');
 CREATE TABLE memories(id INTEGER PRIMARY KEY,character_id TEXT,eternal_id INTEGER,content TEXT,
 priority TEXT,type TEXT,date_created TEXT,is_deleted INTEGER,is_forgotten INTEGER,entities TEXT,access_count INTEGER);
 INSERT INTO memories VALUES
 (1,'A',1,'private A','High','fact','28.12.2026 10:11:12',0,0,'["Ёжик"]',4),
 (2,'A',2,'deleted A','low','fact',NULL,1,0,NULL,0),
 (3,'B',1,'private B','Normal','fact',NULL,0,1,'[]',0);
 "#).unwrap();
        dir
    }
    fn bindings() -> BTreeMap<String, CharacterId> {
        BTreeMap::from([
            ("A".into(), CharacterId::Crazy),
            ("B".into(), CharacterId::Kind),
        ])
    }
    #[test]
    fn explicit_time_identity_and_isolation() {
        let dir = fixture();
        let path = dir.join("world.db");
        let before = fs::read(&path).unwrap();
        let offset = FixedOffset::east_opt(10800).unwrap();
        let (data, report) = project(&path, offset, &bindings()).unwrap();
        let a = &data[&CharacterId::Crazy];
        let b = &data[&CharacterId::Kind];
        assert_ne!(a.records[0].id, b.records[0].id);
        assert_eq!(a.records[0].entities, ["Ёжик"]);
        let origin = a.records[0].origin.unwrap();
        assert_eq!(
            origin.created.unwrap().to_rfc3339(),
            "2026-12-28T07:11:12+00:00"
        );
        assert_eq!(origin.access_count, 4);
        assert_eq!(a.records[1].state, MemoryState::Deleted);
        assert_eq!(b.records[0].state, MemoryState::Forgotten);
        assert_eq!(a.variables["note"]["who"], "雪");
        assert_eq!(b.variables["note"], false);
        assert_eq!(report.system_variables, 1);
        assert!(
            report.owners[&CharacterId::Crazy]
                .excluded_core_variables
                .contains("attitude")
        );
        assert_eq!(before, fs::read(&path).unwrap());
        let mut owners = bindings();
        owners.remove("B");
        assert!(project(&path, offset, &owners).is_err());
        owners.insert("B".into(), CharacterId::Crazy);
        assert!(project(&path, offset, &owners).is_err());
        Connection::open(&path)
            .unwrap()
            .execute_batch("UPDATE memories SET eternal_id=1 WHERE id=2")
            .unwrap();
        assert!(project(&path, offset, &bindings()).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn lore_requires_anchor_and_islands_keep_their_kind() {
        let dir = fixture();
        let path = dir.join("world.db");
        let offset = FixedOffset::east_opt(0).unwrap();
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "ALTER TABLE memories ADD COLUMN lore_age_days INTEGER;
 UPDATE memories SET type='island:preferences' WHERE id=1;
 UPDATE memories SET type='seed_lore',lore_age_days=30 WHERE id=3;",
            )
            .unwrap();
        assert!(project(&path, offset, &bindings()).is_err());
        Connection::open(&path).unwrap().execute_batch("INSERT INTO variables VALUES('_system','lore_world_anchor_utc_v1','2026-12-28T00:00:00+00:00')").unwrap();
        let (data, _) = project(&path, offset, &bindings()).unwrap();
        assert_eq!(
            data[&CharacterId::Crazy].records[0].kind,
            MemoryKind::Island(MemoryIsland::Preferences)
        );
        let lore = &data[&CharacterId::Kind].records[0];
        assert_eq!(lore.kind, MemoryKind::RagOnly);
        assert_eq!(lore.state, MemoryState::Active);
        assert_eq!(lore.lore_date.unwrap().days_before_start, 30);
        fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn knowledge_after_python_history_survives_core_restart() {
        let _serial = crate::runtime::CORE_TEST_MUTEX.lock().await;
        let dir = fixture();
        let path = dir.join("world.db");
        let root = dir.join("stage");
        fs::create_dir(&root).unwrap();
        let history = inspect_python_archive(include_bytes!(
            "../tests/fixtures/python_session_archive_20261103.json"
        ))
        .unwrap();
        let observers = BTreeMap::from([("A".to_owned(), CharacterId::Crazy)]);
        let staged = history
            .bind_memory(&TimelineStore::new(), &observers)
            .unwrap()
            .stage_profile(&root, Some("main"))
            .unwrap();
        let offset = FixedOffset::east_opt(10800).unwrap();
        for expected in [3, 0] {
            let report = Box::pin(import(&root, &path, &bindings(), offset))
                .await
                .unwrap();
            let owners = report["owners"].as_object().unwrap();
            assert_eq!(owners.len(), 2);
            let total = |key: &str| {
                owners
                    .values()
                    .map(|v| v[key].as_u64().unwrap())
                    .sum::<u64>()
            };
            assert_eq!(total("added_memories"), expected);
            assert_eq!(total("added_variables"), if expected == 0 { 0 } else { 2 });
            let repo = SqliteTimelineRepository::open(root.join("timeline.sqlite3")).unwrap();
            let branch = repo.selection().unwrap().unwrap().branch_id;
            assert_eq!(serde_json::json!(branch.0), staged["branch_id"]);
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
