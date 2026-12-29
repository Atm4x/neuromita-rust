use super::{
    config::Options,
    encoder::{self, DIM, MODEL},
    search::{Doc, Source},
};
use crate::identity::CharacterId;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::{path::Path, time::Duration};
use uuid::Uuid;

pub(super) const ERROR: &str = "无法打开记忆索引或配置，请检查文件和磁盘权限";
use crate::memory::{MemoryId, MemoryRecord};
use std::collections::{BTreeMap, BTreeSet};

// Aggregate statistics only. Facts, state and expiration are owned by Timeline.
pub(super) fn counts(
    path: &Path,
    actor: CharacterId,
    branch: Uuid,
    records: &[MemoryRecord],
) -> rusqlite::Result<BTreeMap<MemoryId, u32>> {
    if records.is_empty() {
        return Ok(BTreeMap::new());
    }
    let db = Connection::open(path)?;
    let mut stmt =
        db.prepare("SELECT hits FROM fact_usage WHERE actor=?1 AND branch=?2 AND fact=?3")?;
    let mut out = BTreeMap::new();
    let key = branch.to_string();
    for m in records {
        if let Some(n) = stmt
            .query_row(params![actor.as_str(), key, m.id.0.to_string()], |r| {
                r.get(0)
            })
            .optional()?
        {
            out.insert(m.id, n);
        }
    }
    Ok(out)
}
pub(super) fn record(
    path: &Path,
    actor: CharacterId,
    branch: Uuid,
    ids: &BTreeSet<MemoryId>,
) -> rusqlite::Result<()> {
    let mut db = Connection::open(path)?;
    let tx = db.transaction()?;
    for id in ids {
        tx.execute("INSERT INTO fact_usage VALUES(?1,?2,?3,1) ON CONFLICT(actor,branch,fact) DO UPDATE SET hits=min(4294967295,hits+1)",params![actor.as_str(),branch.to_string(),id.0.to_string()])?;
    }
    tx.commit()
}
pub(super) fn init(path: &Path, root: &Path) -> Result<(Options, Uuid), String> {
    let mut db = Connection::open(path).map_err(|_| ERROR)?;
    let tx = db.transaction().map_err(|_| ERROR)?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS config(id INTEGER PRIMARY KEY CHECK(id=1),revision TEXT NOT NULL,options TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS fact_usage(actor TEXT,branch TEXT,fact TEXT,hits INTEGER NOT NULL,PRIMARY KEY(actor,branch,fact));
    CREATE TABLE IF NOT EXISTS vectors(actor TEXT, digest BLOB, values_f32 BLOB NOT NULL, PRIMARY KEY(actor,digest));
    CREATE TABLE IF NOT EXISTS profiles(name TEXT PRIMARY KEY,options TEXT NOT NULL);").map_err(|_|ERROR)?;
    let result = match tx
        .query_row("SELECT revision,options FROM config WHERE id=1", [], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .optional()
        .map_err(|_| ERROR)?
    {
        Some((revision, data)) => {
            let opts: Options =
                serde_json::from_str(&data).map_err(|_| "检索设置版本不兼容，已保留原文件")?;
            opts.validate()?;
            (opts, Uuid::parse_str(&revision).map_err(|_| ERROR)?)
        }
        None => {
            let opts = Options::from_source(root)?;
            let revision = Uuid::new_v4();
            tx.execute(
                "INSERT INTO config VALUES(1,?1,?2)",
                params![
                    revision.to_string(),
                    serde_json::to_string(&opts).map_err(|_| ERROR)?
                ],
            )
            .map_err(|_| ERROR)?;
            (opts, revision)
        }
    };
    tx.commit().map_err(|_| ERROR)?;
    Ok(result)
}
pub(super) fn save(path: &Path, opts: &Options, revision: Uuid) -> Result<Uuid, String> {
    opts.validate()?;
    let db = Connection::open(path).map_err(|_| ERROR)?;
    let next = Uuid::new_v4();
    let count = db
        .execute(
            "UPDATE config SET revision=?1, options=?2 WHERE revision=?3",
            params![
                next.to_string(),
                serde_json::to_string(opts).map_err(|_| ERROR)?,
                revision.to_string()
            ],
        )
        .map_err(|_| ERROR)?;
    if count == 0 {
        return Err("检索设置已改变，请刷新面板".into());
    }
    Ok(next)
}
pub(super) fn profiles(path: &Path) -> Result<Vec<String>, String> {
    let db = Connection::open(path).map_err(|_| ERROR)?;
    let mut st = db
        .prepare("SELECT name FROM profiles ORDER BY name")
        .map_err(|_| ERROR)?;
    st.query_map([], |r| r.get(0))
        .map_err(|_| ERROR)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| ERROR.into())
}
pub(super) fn add_profile(path: &Path, name: &str, options: &Options) -> Result<(), String> {
    if name.is_empty() || name.chars().count() > 32 || name.chars().any(char::is_control) {
        return Err("请为检索预设输入 1 至 32 个字符".into());
    }
    let db = Connection::open(path).map_err(|_| ERROR)?;
    db.execute(
        "INSERT INTO profiles VALUES(?1,?2)",
        params![name, serde_json::to_string(options).map_err(|_| ERROR)?],
    )
    .map_err(|_| "无法保存同名检索预设，请换一个名称")?;
    Ok(())
}
pub(super) fn load_profile(path: &Path, name: &str) -> Result<Options, String> {
    let db = Connection::open(path).map_err(|_| ERROR)?;
    let data: String = db
        .query_row("SELECT options FROM profiles WHERE name=?1", [name], |r| {
            r.get(0)
        })
        .map_err(|_| "找不到该检索预设")?;
    serde_json::from_str(&data).map_err(|_| "检索预设版本不兼容".into())
}
fn unpack(blob: Vec<u8>) -> Option<Vec<f32>> {
    if blob.len() != 4 * DIM {
        return None;
    }
    let vector = blob
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(f32::from_le_bytes)
        .collect::<Vec<_>>();
    encoder::valid(&vector).then_some(vector)
}
pub(super) fn cached(path: &Path, actor: CharacterId, docs: &mut [Doc]) -> rusqlite::Result<()> {
    let db = Connection::open(path)?;
    let mut st = db.prepare("SELECT values_f32 FROM vectors WHERE actor=?1 AND digest=?2")?;
    for doc in docs.iter_mut().filter(|d| d.vector.is_none() && !d.archive) {
        doc.vector = st
            .query_row(params![actor.as_str(), doc.digest()], |r| r.get(0))
            .optional()?
            .and_then(unpack);
    }
    Ok(())
}
pub(super) fn put(path: &Path, actor: CharacterId, items: &[&Doc]) -> rusqlite::Result<()> {
    let mut db = Connection::open(path)?;
    let tx = db.transaction()?;
    {
        let mut st = tx.prepare("INSERT OR REPLACE INTO vectors VALUES(?1,?2,?3)")?;
        for doc in items.iter().filter(|d| !d.archive) {
            if let Some(vector) = &doc.vector {
                let bytes = vector
                    .iter()
                    .flat_map(|n| n.to_le_bytes())
                    .collect::<Vec<_>>();
                st.execute(params![actor.as_str(), doc.digest(), bytes])?;
            }
        }
    }
    tx.commit()
}

// Never attach the old database to a writable connection. Membership is checked
// again for every query, before using pre-existing Python embeddings.
pub(super) fn legacy(root: &Path, actor: CharacterId, opt: &Options) -> rusqlite::Result<Vec<Doc>> {
    // A checkpointed WAL database otherwise tries to create -wal and -shm
    // even on a read-only connection. Never read through a live write.
    let file = root.join("Histories/world.db");
    let stable = || {
        if ["world.db-wal", "world.db-journal"]
            .iter()
            .any(|s| file.with_file_name(s).exists())
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
        std::fs::metadata(&file)
            .and_then(|m| m.modified())
            .map_err(|_| rusqlite::Error::InvalidPath(file.clone()))
    };
    let before = stable()?;
    let mut uri = reqwest::Url::from_file_path(&file)
        .map_err(|_| rusqlite::Error::InvalidPath(file.clone()))?;
    uri.set_query(Some("mode=ro&immutable=1"));
    let mut db = Connection::open_with_flags(
        uri.as_str(),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )?;
    db.busy_timeout(Duration::from_millis(800))?;
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY;")?;
    let tx = db.transaction()?;
    let mut result = Vec::new();
    for (source,enabled,sql) in [
        (Source::Memory,opt.memory,"SELECT m.content,lower(m.priority),e.embedding FROM memories m
        LEFT JOIN embeddings e ON e.source_table='memories' AND e.source_id=m.eternal_id AND e.character_id=m.character_id AND e.model_name=?2 AND e.dimensions=1024 AND ?3
        WHERE m.character_id=?1 AND m.is_deleted=0 AND m.is_forgotten=0 ORDER BY m.id DESC"),
        (Source::History,opt.history,"SELECT h.content,h.role,e.embedding FROM history h
        LEFT JOIN embeddings e ON e.source_table='history' AND e.source_id=h.id AND e.character_id=h.character_id AND e.model_name=?2 AND e.dimensions=1024 AND ?3
        WHERE h.character_id=?1 AND h.role IN ('user','assistant') AND h.is_deleted=0 ORDER BY h.id DESC")
    ]{
        if enabled==0{continue}
        let mut st=tx.prepare(sql)?;
        let mut rows=st.query(params![actor.wire(),MODEL,opt.vector])?;
        let mut age=0;
        while let Some(row)=rows.next()?{
            let Some(text)=row.get::<_,Option<String>>(0)? else {continue};
            let tag=row.get::<_,Option<String>>(1)?.unwrap_or_default();
            if let Some(mut doc)=Doc::new(source,&text,&tag,age){
                doc.archive=true;
                doc.vector=row.get::<_,Option<Vec<u8>>>(2)?.and_then(unpack);
                result.push(doc);
                age+=1;
            }
        }
    }
    if opt.graph != 0 {
        let mut st=tx.prepare("SELECT s.name || ' · ' || r.predicate || ' · ' || o.name
          FROM graph_relations r JOIN graph_entities s ON r.subject_id=s.id AND s.character_id=r.character_id
          JOIN graph_entities o ON r.object_id=o.id AND o.character_id=r.character_id
          WHERE r.character_id=?1 ORDER BY r.confidence DESC,r.id DESC")?;
        for row in st.query_map([actor.wire()], |r| r.get::<_, String>(0))? {
            if let Some(mut doc) = Doc::new(Source::Graph, &row?, "", 0) {
                doc.archive = true;
                result.push(doc)
            }
        }
    }
    if stable()? != before {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(result)
}
