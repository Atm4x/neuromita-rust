use chrono::FixedOffset;
use neuromita::{
    character::CharacterId,
    timeline::{
        domain::{BranchId, TimelineRepository, TimelineStore},
        selection::TimelineSelectionRepository,
        storage::python_archive::{
            InspectedPythonArchive, MAX_ARCHIVE_BYTES, inspect_python_archive,
            require_fresh_timeline,
        },
        storage::{PythonHardcoreImport, SqliteTimelineRepository},
    },
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fs,
    io::Read,
    path::Path,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const HELP: &str = "neuromita import-python-history --data-dir ABSOLUTE_STAGED_USERDATA [--archive SESSION.json [--branch SOURCE_ID] [--extra-archive SESSION.json]...] [--knowledge WORLD.db --offset +HH:MM] [--canonical-owners | SOURCE=Character ...]
Supply history, knowledge or both. With neither, initialize a fresh Core timeline. Use an offline world copy and a disposable staged profile without a Timeline. Discard the entire stage on any failure. Only --archive selects a branch. profile_ready confirms the staged Rust profile. activation_allowed is always false: no Unity snapshot import or automatic save activation.";

#[derive(Default)]
struct Options<'a> {
    root: Option<&'a Path>,
    archive: Option<&'a Path>,
    extras: Vec<&'a Path>,
    knowledge: Option<&'a Path>,
    branch: Option<&'a str>,
    offset: Option<FixedOffset>,
    canonical: bool,
    owners: BTreeMap<String, CharacterId>,
}

fn parse(args: &[String]) -> Result<Options<'_>> {
    let mut options = Options::default();
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .filter(|s| !s.is_empty() && !s.starts_with("--"))
                .ok_or(HELP)
        };
        match arg {
            "--canonical-owners" if !options.canonical => options.canonical = true,
            "--data-dir" if options.root.is_none() => options.root = Some(Path::new(value()?)),
            "--archive" if options.archive.is_none() => options.archive = Some(Path::new(value()?)),
            "--extra-archive" => options.extras.push(Path::new(value()?)),
            "--branch" if options.branch.is_none() => options.branch = Some(value()?),
            "--knowledge" if options.knowledge.is_none() => {
                options.knowledge = Some(Path::new(value()?))
            }
            "--offset" if options.offset.is_none() => options.offset = Some(value()?.parse()?),
            _ if arg.starts_with("--") => return Err(HELP.into()),
            _ => {
                let (owner, target) = arg.rsplit_once('=').ok_or(HELP)?;
                let id = CharacterId::parse(target).ok_or("Unknown target character")?;
                if owner.is_empty()
                    || options.owners.values().any(|v| *v == id)
                    || options.owners.insert(owner.to_owned(), id).is_some()
                {
                    return Err("Expected one-to-one observer bindings".into());
                }
            }
        }
    }
    if options.root.is_none()
        || (options.archive.is_none() && (options.branch.is_some() || !options.extras.is_empty()))
        || ((options.canonical || (options.archive.is_none() && options.knowledge.is_none()))
            && !options.owners.is_empty())
        || options.knowledge.is_some() != options.offset.is_some()
    {
        return Err(HELP.into());
    }
    if options.canonical {
        options.owners = CharacterId::ALL
            .into_iter()
            .map(|id| (id.as_str().to_owned(), id))
            .collect();
    }
    Ok(options)
}

#[derive(Default)]
struct ProfileScopes {
    hardcore: Vec<PythonHardcoreImport>,
    sandbox: Vec<BranchId>,
    cartridges: BTreeSet<String>,
}

#[cfg(test)]
fn stage_history(options: &Options<'_>, root: &Path) -> Result<Value> {
    stage_archives(options, root, &mut ProfileScopes::default())
}

fn stage_archives(options: &Options<'_>, root: &Path, scopes: &mut ProfileScopes) -> Result<Value> {
    require_fresh_timeline(root)?;
    let Some(path) = options.archive else {
        return Ok(
            json!({"sessions": 0, "events": 0, "receipts": 0, "disclosures": 0, "attachments": 0, "activation_allowed": false, "sqlite_replay_verified": false}),
        );
    };
    let sources = std::iter::once(path)
        .chain(options.extras.iter().copied())
        .map(read_archive)
        .collect::<Result<Vec<_>>>()?;
    let empty = TimelineStore::new();
    let mut bound = Vec::with_capacity(sources.len());
    if options.canonical {
        let mut routes = Vec::new();
        for source in &sources {
            if let Some(db) = options.knowledge
                && let Some(plan) = SqliteTimelineRepository::prepare_python_hardcore(source, db)?
            {
                routes.push(Some(scopes.hardcore.len()));
                scopes.hardcore.push(plan);
            } else {
                scopes.sandbox.extend(
                    source
                        .identities
                        .branches
                        .iter()
                        .map(|b| BranchId(b.candidate_uuid)),
                );
                scopes.cartridges.extend(
                    source
                        .identities
                        .observer_ids
                        .iter()
                        .filter(|id| !options.owners.contains_key(*id))
                        .cloned(),
                );
                routes.push(None);
            }
        }
        for (source, route) in sources.iter().zip(routes) {
            bound.push(if let Some(index) = route {
                let plan = &scopes.hardcore[index];
                plan.archive.bind_memory(&empty, &plan.bindings)?
            } else {
                source.bind_canonical_memory(&empty)?
            });
        }
        let (active, extras) = bound.split_first().ok_or("Missing active session")?;
        return active.stage_profile_with_cartridges(root, options.branch, extras);
    }
    let mut unused = options.owners.clone();
    for source in &sources {
        let mut observers = BTreeMap::new();
        for key in &source.identities.observer_ids {
            let id = options
                .owners
                .get(key)
                .ok_or("Missing Python observer binding")?;
            observers.insert(key.clone(), *id);
            unused.remove(key);
        }
        bound.push(source.bind_memory(&empty, &observers)?);
    }
    if !options.canonical && options.knowledge.is_none() && !unused.is_empty() {
        return Err("Unused Python observer binding".into());
    }
    let (active, extras) = bound.split_first().ok_or("Missing active session")?;
    active.stage_profile_with_extras(root, options.branch, extras)
}

fn read_archive(path: &Path) -> Result<InspectedPythonArchive> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > MAX_ARCHIVE_BYTES as u64 {
        return Err("Expected a bounded SessionArchive file".into());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_ARCHIVE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(inspect_python_archive(&bytes)?)
}

pub async fn run(args: &[String]) -> Result<()> {
    if args == ["--help"] {
        println!("{HELP}");
        return Ok(());
    }
    let options = parse(args)?;
    let root = options.root.ok_or(HELP)?;
    if let Some(db) = options.knowledge
        && !fs::symlink_metadata(db)?.is_file()
    {
        return Err("Expected an offline world database copy".into());
    }
    if root.is_absolute() && !root.try_exists()? {
        fs::create_dir(root)?;
    }
    let mut scopes = ProfileScopes::default();
    let mut report = stage_archives(&options, root, &mut scopes)?;
    if let (Some(db), Some(offset)) = (options.knowledge, options.offset) {
        if scopes.hardcore.is_empty() && scopes.cartridges.is_empty() {
            report["knowledge"] = Box::pin(neuromita::python_knowledge::import(
                root,
                db,
                &options.owners,
                offset,
            ))
            .await?;
        } else {
            let mut repo = SqliteTimelineRepository::open(root.join("timeline.sqlite3"))?;
            let original = repo
                .selection()?
                .ok_or("Missing imported selection")?
                .branch_id;
            let sandbox = if scopes.sandbox.contains(&original) {
                original
            } else if let [only] = scopes.sandbox.as_slice() {
                *only
            } else {
                return Err("Need an unambiguous Python Sandbox selection".into());
            };
            let runs = scopes.hardcore.iter().collect::<Vec<_>>();
            report["knowledge"] = neuromita::python_knowledge::import_scoped(
                root,
                db,
                offset,
                sandbox,
                &runs,
                &scopes.cartridges,
            )?;
            if !runs.is_empty() {
                repo.register_python_hardcore(&runs, sandbox, original)?;
            }
            report["hardcore_sessions"] = json!(runs.len());
            report["hardcore_observers"] =
                json!(runs.iter().map(|plan| plan.owners.len()).sum::<usize>());
            report["cartridge_owners"] = json!(scopes.cartridges.len());
            drop(repo);
            let app = Box::pin(neuromita::app::ApplicationLifecycle::start(
                neuromita::python_knowledge::offline_config(root)?,
            ))
            .await?;
            let expected = app.timeline_selection();
            Box::pin(app.shutdown()).await?;
            if expected.branch_id != original || reopen_selection(root, &mut report)? != expected {
                return Err("Scoped timeline selection changed on reopen".into());
            }
        }
    } else if options.archive.is_none() {
        let config = neuromita::python_knowledge::offline_config(root)?;
        let app = Box::pin(neuromita::app::ApplicationLifecycle::start(config)).await?;
        let expected = app.timeline_selection();
        Box::pin(app.shutdown()).await?;
        if reopen_selection(root, &mut report)? != expected {
            return Err("Fresh Core selection changed on reopen".into());
        }
    }
    if options.knowledge.is_some() {
        reopen_selection(root, &mut report)?;
    }
    report["profile_ready"] = json!(true);
    println!("{report}");
    Ok(())
}

fn reopen_selection(
    root: &Path,
    report: &mut Value,
) -> Result<neuromita::timeline::selection::TimelineSelection> {
    let path = root.join("timeline.sqlite3");
    if !fs::symlink_metadata(&path)?.is_file() {
        return Err("Core did not persist a timeline".into());
    }
    let repo = SqliteTimelineRepository::open(path)?;
    let selection = repo.selection()?.ok_or("Core did not select a branch")?;
    let session = repo.branch(selection.branch_id)?.session_id;
    for (key, value) in [
        ("branch_id", json!(selection.branch_id.0)),
        ("session_id", json!(session.0)),
    ] {
        if report.get(key).is_some_and(|id| id != &value) {
            return Err("Core switched the imported timeline".into());
        }
        report[key] = value;
    }
    report["sqlite_replay_verified"] = json!(true);
    Ok(selection)
}

#[cfg(test)]
mod tests {
    use super::*;
    use neuromita::timeline::storage::archive::export_profile_session;
    use std::path::PathBuf;

    struct Stage(PathBuf);

    impl Stage {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("history-stage-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Stage {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn history_reopens_selected_branch_with_assets_and_preserves_settings() {
        let stage = Stage::new();
        let root = &stage.0;
        let settings = root.join("settings.json");
        fs::write(&settings, b"preserve exactly").unwrap();
        let archive = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/python_session_archive_asset_20261107.json");
        let mut options = Options {
            archive: Some(&archive),
            owners: BTreeMap::from([("A".into(), CharacterId::Crazy)]),
            ..Default::default()
        };
        assert!(stage_history(&options, root).is_err());
        options.branch = Some("missing");
        assert!(stage_history(&options, root).is_err());
        require_fresh_timeline(root).unwrap();
        options.branch = Some("child");
        let report = stage_history(&options, root).unwrap();
        let source = inspect_python_archive(&fs::read(&archive).unwrap()).unwrap();
        let child = source
            .identities
            .branches
            .iter()
            .find(|b| b.source == "child")
            .unwrap();
        assert_eq!(report["branch_id"], json!(child.candidate_uuid));
        assert_eq!(report["sqlite_replay_verified"], true);
        assert_eq!(report["attachments"], 1);
        assert_eq!(report["branches"], 2);
        let before = export_profile_session(root, None).unwrap();
        assert!(stage_history(&options, root).is_err());
        assert_eq!(export_profile_session(root, None).unwrap(), before);
        assert_eq!(fs::read(settings).unwrap(), b"preserve exactly");
    }

    fn session_fixture(stage: &Stage, name: &str, observer: &str) -> PathBuf {
        let mut data: Value = serde_json::from_slice(include_bytes!(
            "../tests/fixtures/python_session_archive_asset_20261107.json"
        ))
        .unwrap();
        data["session_id"] = json!(name);
        for key in ["branches", "events"] {
            for item in data[key].as_array_mut().unwrap() {
                item["session_id"] = json!(name);
            }
        }
        let path = stage.0.join(format!("{name}.json"));
        let document = data
            .to_string()
            .replace(r#""A""#, &json!(observer).to_string());
        fs::write(&path, document).unwrap();
        path
    }

    #[test]
    fn repeatable_extras_reopen_all_sessions_without_switching_active_branch() {
        let stage = Stage::new();
        let root = &stage.0;
        let active = session_fixture(&stage, "active", "A");
        let first = session_fixture(&stage, "first", "B");
        let second = session_fixture(&stage, "second", "A");
        let args = [
            "--data-dir",
            root.to_str().unwrap(),
            "--extra-archive",
            first.to_str().unwrap(),
            "--archive",
            active.to_str().unwrap(),
            "--branch",
            "child",
            "--extra-archive",
            second.to_str().unwrap(),
            "A=Crazy",
            "B=Kind",
        ]
        .map(String::from);
        let options = parse(&args).unwrap();
        let report = stage_history(&options, root).unwrap();
        assert_eq!(report["sessions"], 3);
        assert_eq!(report["branches"], 6);
        assert_eq!(report["events"], 9);
        assert_eq!(report["attachments"], 3);
        assert_eq!(report["observers"], 2);
        assert_eq!(report["profile_ready"], true);
        assert_eq!(report["activation_allowed"], false);
        assert_eq!(report["sqlite_replay_verified"], true);
        let mut receipts = 0;
        let mut disclosures = 0;
        for path in [&active, &first, &second] {
            let input = read_archive(path).unwrap();
            let bindings = input
                .identities
                .observer_ids
                .iter()
                .map(|key| (key.clone(), options.owners[key]))
                .collect();
            let bound = input.bind_memory(&TimelineStore::new(), &bindings).unwrap();
            let plan = bound.prepare_canonical().unwrap();
            receipts += plan.receipt_count();
            disclosures += input.disclosure_sites().len();
            let exported = export_profile_session(root, Some(plan.session_id())).unwrap();
            if path == &active {
                assert_eq!(export_profile_session(root, None).unwrap(), exported);
                let child = input
                    .identities
                    .branches
                    .iter()
                    .find(|b| b.source == "child")
                    .unwrap();
                assert_eq!(report["branch_id"], json!(child.candidate_uuid));
            }
        }
        assert_eq!(report["receipts"], receipts);
        assert_eq!(report["disclosures"], disclosures);
    }

    #[test]
    fn extras_require_active_and_reject_duplicate_sessions_or_unmapped_observers() {
        let args = ["--data-dir", "stage", "--extra-archive", "file.json"].map(String::from);
        assert!(parse(&args).is_err());
        let stage = Stage::new();
        let active = session_fixture(&stage, "active", "A");
        let other = session_fixture(&stage, "other", "B");
        let mut options = Options {
            archive: Some(&active),
            branch: Some("main"),
            extras: vec![&active],
            owners: BTreeMap::from([("A".into(), CharacterId::Crazy)]),
            ..Default::default()
        };
        assert!(stage_history(&options, &stage.0).is_err());
        require_fresh_timeline(&stage.0).unwrap();
        options.extras = vec![&other];
        assert!(stage_history(&options, &stage.0).is_err());
        require_fresh_timeline(&stage.0).unwrap();
        options.owners.insert("B".into(), CharacterId::Kind);
        options.extras.push(&other);
        assert!(stage_history(&options, &stage.0).is_err());
        require_fresh_timeline(&stage.0).unwrap();
    }

    #[tokio::test]
    async fn fresh_core_persists_without_an_archive() {
        let _serial = crate::CORE_TEST_MUTEX.lock().await;
        let stage = Stage::new();
        let root = stage.0.join("UserData");
        let args = ["--data-dir".to_owned(), root.to_str().unwrap().to_owned()];
        Box::pin(run(&args)).await.unwrap();
        assert!(root.join("timeline.sqlite3").is_file());
        let before = export_profile_session(&root, None).unwrap();
        assert!(Box::pin(run(&args)).await.is_err());
        assert_eq!(export_profile_session(&root, None).unwrap(), before);
    }

    #[test]
    fn canonical_owners_are_exact_and_exclusive() {
        let mut args = [
            "--data-dir",
            "stage",
            "--archive",
            "archive.json",
            "--canonical-owners",
        ]
        .map(String::from)
        .to_vec();
        let owners = parse(&args).unwrap().owners;
        assert_eq!(owners["Crazy"], CharacterId::Crazy);
        assert!(!owners.contains_key("crazy"));
        args.push("A=Crazy".to_owned());
        assert!(parse(&args).is_err());
    }

    #[test]
    fn rejects_sidecars_even_without_a_database() {
        let stage = Stage::new();
        let path = stage.0.join("timeline.sqlite3-wal");
        fs::write(&path, b"other session").unwrap();
        assert!(require_fresh_timeline(&stage.0).is_err());
        assert_eq!(fs::read(path).unwrap(), b"other session");
        assert!(!stage.0.join("timeline.sqlite3").exists());
    }

    #[test]
    fn knowledge_requires_offset_and_unique_owners_even_without_history() {
        let mut args = [
            "--data-dir",
            "stage",
            "--knowledge",
            "world.db",
            "Crazy=Crazy",
        ]
        .map(String::from)
        .to_vec();
        assert!(parse(&args).is_err());
        args.extend(["--offset", "+03:00"].map(String::from));
        assert_eq!(
            parse(&args).unwrap().offset.unwrap().local_minus_utc(),
            10800
        );
        args.push("Kind=Crazy".into());
        assert!(parse(&args).is_err());
    }

    #[test]
    #[ignore = "set NM_SCALE_ARCHIVE to the extracted synthetic Dots archive.json"]
    fn dots_scale_history() {
        let stage = Stage::new();
        let archive = PathBuf::from(std::env::var_os("NM_SCALE_ARCHIVE").unwrap());
        let options = Options {
            archive: Some(&archive),
            owners: BTreeMap::from([
                ("A".into(), CharacterId::Crazy),
                ("B".into(), CharacterId::Kind),
            ]),
            ..Default::default()
        };
        let report = stage_history(&options, &stage.0).unwrap();
        assert_eq!(report["events"], 960);
        assert_eq!(report["receipts"], 960);
        assert_eq!(report["disclosures"], 200);
        assert_eq!(report["sqlite_replay_verified"], true);
        export_profile_session(&stage.0, None).unwrap();
    }
}
