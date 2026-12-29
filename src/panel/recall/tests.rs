use super::*;
use crate::memory::{CharacterMemories, MemoryChange, MemoryId, MemoryState};
use std::fs;
#[test]
fn rerank_settings_and_candidate_order() {
    let mut saved = serde_json::to_value(Options::default()).unwrap();
    for name in [
        "rerank",
        "rank_top",
        "rank_ratio",
        "rank_max",
        "rank_timeout",
        "blend",
    ] {
        saved.as_object_mut().unwrap().remove(name);
    }
    let mut opt: Options = serde_json::from_value(saved).unwrap();
    opt.validate().unwrap();
    assert_eq!(search::candidate_count(&opt, 5), 0);
    opt.rerank = 1;
    opt.limit = 1;
    assert_eq!(search::candidate_count(&opt, 2), 2);
    assert_eq!(search::candidate_count(&opt, 50), 30);
    assert_eq!(search::candidate_count(&opt, 100), 40);
    opt.rank_max = 4;
    assert_eq!(search::candidate_count(&opt, 100), 4);
    let mut hits = [3., 2., 1.].map(|score| Hit {
        fact_id: None,
        is_graph: false,
        source: String::new(),
        methods: String::new(),
        score,
        text: score.to_string(),
    });
    search::blend_scores(&mut hits[..2], &[0.01, 0.99], opt.blend);
    assert_eq!(hits[0].text, "2");
    assert_eq!(hits[2].text, "1");
    assert!(hits[0].methods.contains("重排"));
    hits[2].is_graph = true;
    let mut selected = hits.into_iter().collect();
    opt.graph = 1;
    opt.graph_min = 3;
    search::finalize(&mut selected, &opt);
    assert_eq!(selected.len(), 1);
    assert!(selected[0].is_graph);
    opt.blend = 0;
    assert_eq!(search::candidate_count(&opt, 100), 0);
}

#[test]
fn config_reads_only_supported_fields_and_guards_revisions() {
    let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
    fs::create_dir_all(root.join("Settings")).unwrap();
    fs::write(root.join("Settings/settings.json"),r#"{"RAG_VECTOR_SEARCH_ENABLED":false,"RAG_USE_RRF":true,"RAG_SIM_THRESHOLD":"0.45","RAG_MAX_RESULTS":"8","API_KEY":"fixture-secret","archive":true}"#).unwrap();
    let path = root.join("recall.db");
    let (mut opt, id) = store::init(&path, &root).unwrap();
    assert_eq!(
        (opt.threshold, opt.mode, opt.limit, opt.vector, opt.archive),
        (45, 3, 8, 0, 0)
    );
    assert!(!serde_json::to_string(&opt).unwrap().contains("secret"));
    assert!(opt.edit("API_KEY", 1).is_err());
    assert!(opt.edit("threshold", 99).is_err());
    opt.edit("threshold", 1).unwrap();
    let next = store::save(&path, &opt, id).unwrap();
    assert!(store::save(&path, &opt, id).is_err());
    let (reopened, revision) = store::init(&path, &root).unwrap();
    assert_eq!((reopened.threshold, revision), (50, next));
    store::add_profile(&path, "A", &opt).unwrap();
    assert!(store::add_profile(&path, "A", &opt).is_err());
    assert_eq!(store::load_profile(&path, "A").unwrap().threshold, 50);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn additions_are_guarded_and_capacity_respects_critical_and_protected() {
    let mut book = CharacterMemories::default();
    let mut critical = MemoryRecord::fact(MemoryId::new(), MemoryPriority::Critical, "姓名");
    critical.protected = true;
    let low = MemoryRecord::fact(MemoryId::new(), MemoryPriority::Low, "短期信息");
    for item in [critical.clone(), low.clone()] {
        book.apply_committed(&MemoryChange::Upsert(item)).unwrap();
    }
    let opts = Options {
        capacity: 2,
        ..Default::default()
    };
    let proposal = fact("请记住，我喜欢青苹果", &opts, &book.list()).unwrap();
    assert!(proposal.expires.unwrap() > epoch_ms());
    for c in book.admit_fact(&proposal, &BTreeMap::new()) {
        book.apply_committed(&c).unwrap();
    }
    assert_eq!(book.list().len(), 2);
    assert_eq!(book.get(low.id).unwrap().state, MemoryState::Forgotten);
    assert_eq!(book.get(critical.id), Some(&critical));
    assert!(book.admit_fact(&proposal, &BTreeMap::new()).is_empty());
    assert!(fact("请记住，我喜欢青苹果", &opts, &book.list()).is_none());
    assert!(fact("我喜欢吃什么？", &opts, &[]).is_none());
    assert!(fact("/记住 内容", &opts, &[]).is_none());
    assert!(fact("请记住，", &opts, &[]).is_none());
}
#[test]
fn visible_only_corpus_and_chinese_graph() {
    let mut records = Vec::new();
    for state in [
        MemoryState::Active,
        MemoryState::Deleted,
        MemoryState::Forgotten,
    ] {
        let mut m = MemoryRecord::fact(MemoryId::new(), MemoryPriority::High, "我喜欢蓝莓");
        m.state = state;
        records.push(m);
    }
    let mut expired = records[0].clone();
    expired.expires_at_unix_ms = Some(1);
    records.push(expired);
    let opts = Options {
        graph: 1,
        ..Default::default()
    };
    let docs = search::local(CharacterId::Cappie, &opts, &records, &[], 0);
    assert_eq!(docs.len(), 2);
    assert!(search::tokenize("零点环城").contains(&"环城".to_string()));
    assert!(!encoder::valid(&[0.; 1024]));
    assert!(!encoder::valid(&[f32::NAN; 1024]));
}
#[test]
fn immutable_archive_matches_eternal_ids_and_excludes_other_roles_and_wal() {
    let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
    fs::create_dir_all(root.join("Histories")).unwrap();
    let file = root.join("Histories/world.db");
    let db = rusqlite::Connection::open(&file).unwrap();
    db.execute_batch("CREATE TABLE memories(id,eternal_id,character_id,content,priority,is_deleted,is_forgotten);
    INSERT INTO memories VALUES(7,91,'11','苹果','High',0,0),(8,92,'11','忘记','low',0,1),(9,93,'11','删除','low',1,0),(10,91,'Kind','其他','low',0,0);
    CREATE TABLE embeddings(source_table,source_id,character_id,model_name,dimensions,embedding);").unwrap();
    let mut vec = vec![0u8; 4096];
    vec[..4].copy_from_slice(&1f32.to_le_bytes());
    db.execute(
        "INSERT INTO embeddings VALUES('memories',91,'11',?1,1024,?2)",
        rusqlite::params![encoder::MODEL, vec],
    )
    .unwrap();
    drop(db);
    let original = fs::read(&file).unwrap();
    let opts = Options {
        history: 0,
        ..Default::default()
    };
    let docs = store::legacy(&root, CharacterId::Gyaru, &opts).unwrap();
    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0].vector.as_ref().unwrap().len(), 1024);
    assert_eq!(fs::read(&file).unwrap(), original);
    fs::write(root.join("Histories/world.db-wal"), []).unwrap();
    assert!(store::legacy(&root, CharacterId::Gyaru, &opts).is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn access_only_counts_rendered_local_facts_and_never_shortens_ttl() {
    let mut opt = Options::default();
    let mut m = MemoryRecord::fact(
        MemoryId::new(),
        MemoryPriority::Normal,
        "玩家说「我喜欢喝茶」",
    );
    let day = 86_400_000;
    let now = epoch_ms();
    let expiry = now + 10 * day;
    assert!(renew(&opt, &m, 0, now).is_none());
    m.expires_at_unix_ms = Some(expiry);
    let a = renew(&opt, &m, 0, now).unwrap();
    let b = renew(&opt, &m, 1, now).unwrap();
    assert!(a > b && b > expiry);
    assert!(
        (a - expiry + b - expiry).abs_diff((30. * day as f64 * 0.5 * 3_f64.ln()).round() as u64)
            <= 1
    );
    assert!(renew(&opt, &m, 0, expiry).is_none());
    opt.ttl_mode = 0;
    assert!(renew(&opt, &m, 0, now).is_none());
    opt.ttl_mode = 2;
    assert_eq!(renew(&opt, &m, 0, now), Some(now + 30 * day));
    m.protected = true;
    assert!(renew(&opt, &m, 0, now).is_none());
    m.protected = false;
    m.priority = MemoryPriority::Critical;
    assert!(renew(&opt, &m, 0, now).is_none());
    let mut used = BTreeSet::new();
    let hits = (0..15)
        .map(|_| Hit {
            fact_id: Some(MemoryId::new()),
            is_graph: false,
            source: "长期记忆".into(),
            text: "茶".repeat(700),
            methods: String::new(),
            score: 1.,
        })
        .collect();
    assert!(render(hits, None, &mut used).is_some());
    assert!(!used.is_empty() && used.len() < 15);
}

#[test]
fn usage_is_scoped_to_actor_and_branch_and_decides_equal_priority() {
    let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
    fs::create_dir_all(&root).unwrap();
    let path = root.join("recall.db");
    store::init(&path, &root).unwrap();
    let branch = Uuid::new_v4();
    let actor = CharacterId::Cappie;
    let mut book = CharacterMemories::default();
    for text in ["甲", "乙"] {
        book.apply_committed(&MemoryChange::Upsert(MemoryRecord::fact(
            MemoryId::new(),
            MemoryPriority::Normal,
            text,
        )))
        .unwrap();
    }
    let records = book.list();
    let hot = records[0].id.min(records[1].id);
    store::record(&path, actor, branch, &BTreeSet::from([hot])).unwrap();
    let counts = store::counts(&path, actor, branch, &records).unwrap();
    assert_eq!(counts[&hot], 1);
    assert!(
        store::counts(&path, CharacterId::Kind, branch, &records)
            .unwrap()
            .is_empty()
    );
    assert!(
        store::counts(&path, actor, Uuid::new_v4(), &records)
            .unwrap()
            .is_empty()
    );
    let proposal = fact(
        "请记住，我喜欢葡萄",
        &Options {
            capacity: 2,
            ..Default::default()
        },
        &records,
    )
    .unwrap();
    for c in book.admit_fact(&proposal, &counts) {
        book.apply_committed(&c).unwrap();
    }
    assert!(book.list().iter().any(|r| r.id == hot));
    assert!(book.list().iter().any(|r| r.content.contains("葡萄")));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn prior_retrieval_profiles_get_only_the_new_defaults() {
    let mut v = serde_json::to_value(Options::default()).unwrap();
    for key in ["ttl_mode", "access_weight", "use_access"] {
        v.as_object_mut().unwrap().remove(key);
    }
    let config: Options = serde_json::from_value(v.clone()).unwrap();
    assert_eq!(
        (config.ttl_mode, config.access_weight, config.use_access),
        (1, 50, 1)
    );
    v.as_object_mut().unwrap().remove("enabled");
    assert!(serde_json::from_value::<Options>(v).is_err());
}
