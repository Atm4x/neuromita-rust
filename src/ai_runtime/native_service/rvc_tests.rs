use super::*;
use crate::{
    ai_runtime::{
        native_https::DownloadStage,
        native_model::{NativeModelLaunch, NativeModelProcess, VendorWorkerContract},
        native_speech::RoutedSpeechVoice,
        native_worker_rvc::RvcSession,
        voice_set::{self, VoiceSet, VoiceSetReference},
    },
    character::CharacterId,
    settings::{
        MemorySettingsRepository, SettingsConfig, SettingsLifecycle, SettingsSource,
        SpeechModelReference, SpeechSettings, TtsBackend, Volume,
    },
    voice::{UnavailableVoiceProvider, VoiceOptions, VoiceProvider},
};
use serde_json::json;
use std::{ffi::OsString, fs};

struct FixtureRoot(PathBuf);
impl Drop for FixtureRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

async fn receipt(root: &Path, family: &str, model: &str, service: &str) -> String {
    let package = native_worker_package::bundled_index()
        .unwrap()
        .into_iter()
        .find(|package| package.package_id == family)
        .unwrap();
    let record = InstalledWorkerResource::new(
        package.clone(),
        WorkerModelRequest {
            package_id: family.into(),
            archive_sha256: package.archive.sha256.clone(),
            model_id: model.into(),
            local_artifacts: Default::default(),
            tensorrt: None,
        },
        Some(service),
    );
    if !package.is_active(root) {
        let slot = package.worker_dir(root).unwrap();
        fs::create_dir_all(&slot).unwrap();
        worker_store::write_descriptor(&slot, &package).unwrap();
    }
    let fixture = super::super::native_worker_weights::WorkerWeightsPlan {
        model_id: model.into(), source_revision: "a".repeat(40), launch_arguments: Vec::new(), downloads: Vec::new(),
    };
    let (progress, _) = mpsc::unbounded_channel();
    record.install(root, fixture, &BTreeMap::new(), &CancellationToken::new(), &progress).await.unwrap();
    family.to_owned()
}

#[cfg(unix)]
#[test]
fn recipe_partial_publication_retries_exact_resources_without_overwriting_settings() {
    // The production archive extractor invokes Windows tar.exe. Use the same
    // extraction command against an isolated tar fixture in a child test
    // process rather than mutating the parent process's environment.
    const CHILD: &str = "NEUROMITA_RECIPE_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let system = FixtureRoot(std::env::temp_dir().join(format!("recipe-test-system-{}", Uuid::new_v4())));
        fs::create_dir_all(system.0.join("System32")).unwrap();
        std::os::unix::fs::symlink("/usr/bin/tar", system.0.join("System32/tar.exe")).unwrap();
        let name = format!("{}::recipe_partial_publication_retries_exact_resources_without_overwriting_settings", module_path!().split_once("::").unwrap().1);
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &name, "--nocapture"])
            .env(CHILD, "1").env("SystemRoot", &system.0).output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success() && stdout.contains("1 passed"), "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
        return;
    }
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async { tokio::time::timeout(std::time::Duration::from_secs(30), async {
        use super::super::native_worker_weights::LocalWorkerArtifact;
        use crate::ai_runtime::native_registry::NativeFileRef;
        use crate::lifecycle::Lifecycle;
        use std::os::unix::fs::MetadataExt;
        let root = FixtureRoot(std::env::temp_dir().join(format!("recipe-partial-{}", Uuid::new_v4())));
        fs::create_dir_all(&root.0).unwrap();
        let lifecycle = SettingsLifecycle::prepare(SettingsConfig {
            source: SettingsSource::initial(AppSettings::initial_profile()),
            repository: Arc::new(MemorySettingsRepository::new()),
        }).await.unwrap();
        let settings = lifecycle.owner();
        let stop = CancellationToken::new();
        let persistence = tokio::spawn(lifecycle.run(stop.clone()));
        let owner = AiHubNativeService::with_profile_settings(root.0.clone(), ServiceWorkerRegistry::new(), InstallationOwner::new(root.0.join("AIData")), Some(settings.clone()));
        let packages = owner.worker_package_root();
        let family = "silero-tts";
        let ids = ["v3_en", "v5_ru"];
        let content = [b"fixture English".as_slice(), b"fixture Russian".as_slice()];
        let pin = |path: &str, bytes: &[u8]| NativeFileRef {
            path: path.into(), size_bytes: bytes.len() as u64, sha256: voice_set::digest(bytes),
        };
        let executable = b"not an executable; archive fixture only";
        let manifest = serde_json::to_vec(&json!({
            "schema_version":1,"worker_protocol":1,"package_id":family,"package_version":"1.0.0","source_revision":"a".repeat(40),
            "os":"windows","arch":"x86_64","executable":pin("fixture.exe",executable),"backends":["cpu"],
            "install_plan":"models.json", "models":ids.map(|id| json!({"model_id":id,"service":"tts","artifact_arguments":["--checkpoint"]}))
        })).unwrap();
        let plans = serde_json::to_vec(&json!({"schema_version":1,"models":ids.iter().zip(content).map(|(id,bytes)| json!({
            "model_id":id,"service":"tts","source_revision":"a".repeat(40),"launch_arguments":[],
            "downloads":[{"role":"checkpoint","argument":"--checkpoint","path":"checkpoint.pt","size_bytes":bytes.len(),"sha256":voice_set::digest(bytes)}]
        })).collect::<Vec<_>>()})).unwrap();
        let mut archive = tar::Builder::new(Vec::new());
        for (name, bytes) in [("worker-package.json",manifest.as_slice()),("models.json",plans.as_slice()),("fixture.exe",executable.as_slice())] {
            let mut header = tar::Header::new_gnu();
            header.set_mode(0o644); header.set_size(bytes.len() as u64); header.set_cksum();
            archive.append_data(&mut header,name,bytes).unwrap();
        }
        let archive = archive.into_inner().unwrap();
        let package = WorkerPackage { package_id:family.into(), package_version:"1.0.0".into(),source_revision:"a".repeat(40),archive:pin("silero-tts_v1.0.0_win_x86_64.zip",&archive) };
        let worker = packages.join(family);
        fs::create_dir_all(worker.join("runtime")).unwrap();
        worker_store::write_descriptor(&worker,&package).unwrap();
        fs::write(worker.join("runtime/worker-package.zip"),archive).unwrap();
        fs::write(worker.join("runtime/fixture.exe"),executable).unwrap();
        let selection = WorkerRecipeSelection { package_id:family.into(),archive_sha256:package.archive.sha256.clone(),model_ids:ids.map(str::to_owned).to_vec(),include_rvc:false,replace_archive:None };
        let cancel = CancellationToken::new();
        let mut requests = BTreeMap::new();
        for (id, bytes) in ids.iter().zip(content) {
            let source = root.0.join(format!("{id}.pt"));
            fs::write(&source,bytes).unwrap();
            let request = WorkerModelRequest { package_id:family.into(),archive_sha256:package.archive.sha256.clone(),model_id:(*id).into(),tensorrt:None,local_artifacts:BTreeMap::from([
                ("--checkpoint".into(),LocalWorkerArtifact {file:pin("checkpoint.pt",bytes),source:Some(source),retained:false})]) };
            requests.insert((family.into(),(*id).into()),request);
        }
        let reviewed = settings.snapshot_all().unwrap().revision;
        let observed = owner.observe_catalog().await.unwrap();
        let (mut projection,metadata) = owner.observed_package(package.clone(),&observed).await.unwrap();
        assert!(projection.package_verified);
        // Only host-admission is overridden for this Linux fixture. Transfers,
        // pin verification, publication, operation owner and settings are real.
        projection.host_supported = true;
        let entry = owner.recipe_entry(&projection,&metadata,&selection.model_ids,&mut requests,false,false,false,&mut Vec::new()).unwrap();
        let mut plan = WorkerRecipePlan {review_id:Uuid::nil(),selection:selection.clone(),entries:vec![entry],runtimes:vec![],pending_rvc:None,settings_revision:Some(reviewed),inventory_revision:0};
        fs::remove_file(root.0.join("v5_ru.pt")).unwrap();
        let mut progress = RecipeProgress::default();
        let result = owner.execute_worker_recipe(&plan,&requests,false,&cancel,None,&mut progress).await;
        let outcome = progress.finish(result);
        let interruption = outcome.interruption.unwrap();
        assert!(!interruption.cancelled);
        assert_eq!(interruption.published,vec![WorkerRecipePublication::Model { package_id:family.into(),model_id:"v3_en".into() }]);
        assert!(InstalledWorkerResource::read(&packages,family,"v3_en").unwrap().is_some());
        assert!(InstalledWorkerResource::read(&packages,family,"v5_ru").unwrap().is_none());
        assert_eq!(settings.snapshot_all().unwrap().revision,reviewed);
        let first = worker.join("resources/v3_en/weights/checkpoint.pt");
        let inode = fs::metadata(&first).unwrap().ino();
        assert_eq!(fs::read(&first).unwrap(),content[0]);
        // Re-review obtains the first model's actual installed input pins, even
        // though its original external source has disappeared.
        fs::remove_file(root.0.join("v3_en.pt")).unwrap();
        fs::write(root.0.join("v5_ru.pt"),content[1]).unwrap();
        requests.remove(&(family.into(),"v3_en".into()));
        let (mut projection,metadata) = owner.observed_package(package.clone(),&owner.observe_catalog().await.unwrap()).await.unwrap();
        projection.host_supported = true;
        plan.entries = vec![owner.recipe_entry(&projection,&metadata,&selection.model_ids,&mut requests,false,false,false,&mut Vec::new()).unwrap()];
        assert!(plan.entries[0].models[0].installed);
        assert_eq!(plan.entries[0].models[0].bytes,0);
        assert!(requests[&(family.into(),"v3_en".into())].local_artifacts["--checkpoint"].source.is_none());
        let user_choice = WorkerExecutionPreference {backend:NativeBackend::Flex,gpu:None};
        settings.edit::<NativeWorkerSettings>(|s| s.set(family.into(),"v3_en".into(),user_choice)).unwrap();
        let user_revision = settings.snapshot_all().unwrap().revision;
        let mut progress = RecipeProgress::default();
        let result = owner.execute_worker_recipe(&plan,&requests,false,&cancel,None,&mut progress).await;
        let outcome = progress.finish(result);
        assert!(outcome.interruption.is_none());
        assert!(!outcome.reused);
        assert!(outcome.warning.unwrap().contains("execution preferences could not be saved"));
        assert_eq!(fs::metadata(&first).unwrap().ino(),inode);
        assert!(InstalledWorkerResource::read(&packages,family,"v5_ru").unwrap().is_some());
        let snapshot = settings.snapshot_all().unwrap();
        assert_eq!(snapshot.revision,user_revision);
        let saved = snapshot.values.native_workers.for_package(family).unwrap();
        assert_eq!(saved.get("v3_en"),Some(&user_choice));
        assert!(saved.get("v5_ru").is_none());
        // A final review consumes only canonical records, with no transfer or
        // duplicate weight files, and fills only the missing default.
        fs::remove_file(root.0.join("v5_ru.pt")).unwrap();
        requests.clear();
        let (mut projection,metadata) = owner.observed_package(package.clone(),&owner.observe_catalog().await.unwrap()).await.unwrap();
        projection.host_supported = true;
        plan.entries = vec![owner.recipe_entry(&projection,&metadata,&selection.model_ids,&mut requests,false,false,false,&mut Vec::new()).unwrap()];
        plan.settings_revision = Some(user_revision);
        assert_eq!(plan.download_bytes(),0);
        let mut progress = RecipeProgress::default();
        let result = owner.execute_worker_recipe(&plan,&requests,false,&cancel,None,&mut progress).await;
        let outcome = progress.finish(result);
        assert!(outcome.interruption.is_none() && outcome.reused && outcome.warning.is_none());
        assert_eq!(fs::metadata(&first).unwrap().ino(),inode);
        let snapshot = settings.snapshot_all().unwrap();
        assert_eq!(snapshot.values.native_workers.for_package(family).unwrap().get("v3_en"),Some(&user_choice));
        assert!(snapshot.values.native_workers.for_package(family).unwrap().contains_key("v5_ru"));
        assert!(!root.0.join("AIData/operations").exists(), "Vendor resource operations must not write journals");
        owner.shutdown().await;
        stop.cancel();
        persistence.await.unwrap().unwrap();
    }).await.expect("recipe fixture exceeded its time budget"); });
}

#[tokio::test]
async fn generic_worker_launch_requires_canonical_resource() {
    let root = FixtureRoot(std::env::temp_dir().join(format!("worker-uninstalled-{}", Uuid::new_v4())));
    fs::create_dir_all(&root.0).unwrap();
    let owner = AiHubNativeService::new(root.0.clone());
    let package = native_worker_package::bundled_index().unwrap().into_iter().find(|p| p.package_id == "silero-tts").unwrap();
    let request = WorkerModelRequest {
        package_id: package.package_id.clone(), archive_sha256: package.archive.sha256.clone(),
        model_id: "v5_ru".into(), local_artifacts: Default::default(), tensorrt: None,
    };
    let error = owner.start_indexed_worker(&request, NativeBackend::Cpu, None).await.unwrap_err();
    assert!(error.contains("resource is not installed"));
    let packages = owner.worker_package_root();
    receipt(&packages, "silero-tts", "v5_ru", "tts").await;
    let mut stale = request;
    stale.archive_sha256 = "a".repeat(64);
    let error = owner.start_indexed_worker(&stale, NativeBackend::Cpu, None).await.unwrap_err();
    assert!(error.contains("resource changed"));
}

fn create_voice_set(root: &Path) -> VoiceSetReference {
    let wav = [
        b"RIFF".as_slice(),
        &[38, 0, 0, 0],
        b"WAVEfmt ",
        &[
            16, 0, 0, 0, 1, 0, 1, 0, 192, 93, 0, 0, 128, 187, 0, 0, 2, 0, 16, 0,
        ],
        b"data",
        &[2, 0, 0, 0, 1, 0],
    ]
    .concat();
    let resources = [
        ("reference.wav", wav.as_slice()),
        ("reference.txt", b"fixture transcript".as_slice()),
        ("crazy.pth", b"crazy".as_slice()),
        ("crazy.index", b"index".as_slice()),
        ("kind.pth", b"kind".as_slice()),
        ("reject.pth", b"reject".as_slice()),
    ];
    let file = |name: &str| {
        let bytes = resources.iter().find(|(path, _)| *path == name).unwrap().1;
        json!({"path":name,"size_bytes":bytes.len(),"sha256":voice_set::digest(bytes)})
    };
    let reference = json!({"audio":file("reference.wav"),"transcript":file("reference.txt")});
    let characters = [("Crazy","crazy.pth",Some("crazy.index")), ("Kind","kind.pth",None), ("Cappie","reject.pth",None)].map(|(character,voice,index)| json!({"character":character,"short_reference":reference,"long_reference":reference,"rvc_v2":{"checkpoint":file(voice),"index":index.map(file)}}));
    let manifest = serde_json::to_vec(&json!({"schema_version":1,"id":"rvc-fixture","version":"1","name":"fixture","locale":"ru","authors":["fixture"],"license":"test","characters":characters})).unwrap();
    let identity = VoiceSetReference {
        id: "rvc-fixture".into(),
        revision: voice_set::digest(&manifest),
    };
    let dir = root.join(&identity.id).join(&identity.revision);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("manifest.json"), manifest).unwrap();
    for (name, bytes) in resources {
        fs::write(dir.join(name), bytes).unwrap();
    }
    identity
}

async fn worker(
    root: &Path,
    exe: &Path,
    family: &str,
    model: &str,
    contract: VendorWorkerContract,
) -> IndexedWorkerSession {
    let dirs = DownloadStage::new(root, "fixture").unwrap();
    let launch = NativeModelLaunch {
        model_id: model.into(),
        executable: exe.into(),
        executable_sha256: ring::digest::digest(&ring::digest::SHA256, &fs::read(exe).unwrap())
            .as_ref()
            .try_into()
            .unwrap(),
        model_directory: root.into(),
        runtime_directory: root.into(),
        backend: NativeBackend::Cpu,
        request_timeout: Duration::from_secs(3),
        speech_contract_version: None,
        speech_capabilities: vec![],
    };
    let args = vec![
        OsString::from("--family"),
        family.into(),
        "--input-dir".into(),
        dirs.package.clone().into_os_string(),
        "--output-dir".into(),
        dirs.runtime.clone().into_os_string(),
        "--log".into(),
        root.join(format!("{family}.log")).into_os_string(),
    ];
    let mut process = NativeModelProcess::start_vendor(
        launch,
        args,
        contract,
        (family != "rvc-v2").then_some("tts"),
    )
    .await
    .unwrap();
    process.load().await.unwrap();
    process.warmup().await.unwrap();
    process.refresh().await.unwrap();
    IndexedWorkerSession::fixture(process, dirs)
}

#[tokio::test]
async fn cancelled_update_waiting_for_inference_keeps_running_worker() {
    let root = FixtureRoot(std::env::temp_dir().join(format!("worker-update-cancel-{}", Uuid::new_v4())));
    fs::create_dir_all(&root.0).unwrap();
    let exe = root.0.join("worker");
    assert!(std::process::Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .args(["--edition=2024", concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/native_rvc_protocol_worker.rs"), "-o"])
        .arg(&exe).status().unwrap().success());
    let packages = root.0.join("AIData/WorkerPackages");
    let family = receipt(&packages, "silero-tts", "fixture", "tts").await;
    let old = worker_store::active_package(&packages, &family).unwrap().unwrap();
    let mut next = old.clone();
    next.package_version = "999.0.0".into();
    next.archive.sha256 = "a".repeat(64);
    next.archive.path = format!("{}_v{}_win_x86_64.zip", next.package_id, next.package_version);
    let candidate = worker_store::candidate(&packages, &family).unwrap();
    fs::create_dir_all(&candidate).unwrap();
    worker_store::write_descriptor(&candidate, &next).unwrap();
    let records = InstalledWorkerResource::models_for_package(&packages, &old).unwrap();
    let registry = ServiceWorkerRegistry::new();
    let native = AiHubNativeService::with_registry(root.0.clone(), registry.clone());
    // Startup recovery discards unfinished staging. Recreate the verified test
    // candidate as a post-preflight publication fixture, not a publisher ZIP.
    fs::create_dir_all(&candidate).unwrap();
    if !candidate.join("package.json").exists() { worker_store::write_descriptor(&candidate, &next).unwrap(); }
    let expected = ServiceModel { service: AiService::Tts, model: SpeechModelReference::rust("fixture", &family).into() };
    let claim = registry.claim(expected.clone()).unwrap();
    let session = Arc::new(IndexedSpeechSession::new(
        worker(&root.0, &exe, &family, "fixture", VendorWorkerContract::Silero).await,
        NativeRevisionChoice { model_id: "fixture".into(), manifest_sha256: [0xa; 32], backend: NativeBackend::Cpu },
        family.clone(), claim,
    ));
    native.state.lock().await.indexed_speech.insert(NativeSpeechKind::Tts, session.clone());
    let inference = registry.inference_gate(AiService::Tts).await;
    let cancel = CancellationToken::new();
    let result = {
        let publication = native.publish_worker_update(&old, &next, &records, None, None, &cancel);
        tokio::pin!(publication);
        assert!(tokio::time::timeout(Duration::from_millis(20), &mut publication).await.is_err());
        cancel.cancel();
        let result = tokio::time::timeout(Duration::from_secs(1), &mut publication).await.unwrap();
        drop(inference);
        result
    };
    assert_eq!(result.unwrap_err(), "Installation cancelled");
    assert_eq!(worker_store::active_package(&packages, &family).unwrap(), Some(old));
    assert_eq!(registry.active(AiService::Tts).unwrap(), Some(expected));
    assert!(Arc::ptr_eq(native.state.lock().await.indexed_speech.get(&NativeSpeechKind::Tts).unwrap(), &session));
    assert_eq!(session.snapshot(NativeSpeechKind::Tts).worker.unwrap().phase, NativePhase::Ready);
    drop(session);
    native.shutdown().await;
}

#[tokio::test]
async fn all_four_tts_route_through_one_rvc_session_and_release_on_disable() {
    let root = FixtureRoot(std::env::temp_dir().join(format!("rvc-routing-{}", Uuid::new_v4())));
    fs::create_dir_all(&root.0).unwrap();
    let exe = root.0.join("worker");
    assert!(
        std::process::Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .args([
                "--edition=2024",
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/tests/fixtures/native_rvc_protocol_worker.rs"
                ),
                "-o"
            ])
            .arg(&exe)
            .status()
            .unwrap()
            .success()
    );
    let receipts = root.0.join("AIData/WorkerPackages");
    fs::create_dir_all(&receipts).unwrap();
    let set_root = root.0.join("AIData/VoiceSets");
    let voice_set = create_voice_set(&set_root);
    let rvc = InstalledWorkerReference {
        model_id: "rvc_fixture".into(),
        package_id: receipt(&receipts, "rvc-v2", "rvc_fixture", "voice_conversion").await,
    };
    let execution = WorkerExecutionPreference {
        backend: NativeBackend::Cpu,
        gpu: None,
    };
    let mut initial = AppSettings::initial_profile();
    initial.speech.tts.enabled = true;
    initial.speech.tts.backend = TtsBackend::Local;
    initial.speech.voice_set = Some(voice_set.clone());
    initial.speech.rvc_model = Some(rvc.clone());
    initial
        .native_workers
        .set("rvc-v2".into(), rvc.model_id.clone(), execution);
    let settings = SettingsLifecycle::prepare(SettingsConfig {
        source: SettingsSource::initial(initial),
        repository: Arc::new(MemorySettingsRepository::new()),
    })
    .await
    .unwrap();
    let owner = settings.owner();
    let registry = ServiceWorkerRegistry::new();
    let native = AiHubNativeService::with_profile_settings(
        root.0.clone(),
        registry.clone(),
        InstallationOwner::new(root.0.join("AIData")),
        Some(owner.clone()),
    );
    let router = RoutedSpeechVoice::new(
        owner.clone(),
        Arc::new(UnavailableVoiceProvider),
        Some(native.clone()),
        registry.clone(),
    );
    let set = VoiceSet::open(&set_root, &voice_set).unwrap();
    let voice = set.rvc_voice(CharacterId::Crazy).unwrap();
    voice.verify().unwrap();
    let rvc_claim = registry
        .claim(ServiceModel {
            service: AiService::VoiceConversion,
            model: AiModelIdentity {
                model_id: rvc.model_id.clone(),
                implementation: WorkerImplementation::Rust,
                source: Some(NativeModelSource::from_key(&rvc.package_id)),
            },
        })
        .unwrap();
    *native.rvc.lock().await = Some(RvcSession::new(
        worker(
            &root.0,
            &exe,
            "rvc-v2",
            "rvc_fixture",
            VendorWorkerContract::Rvc,
        )
        .await,
        rvc.clone(),
        execution,
        voice.clone(),
        rvc_claim,
    ));
    let speak = |character| {
        router.synthesize(
            Arc::from("test"),
            VoiceOptions {
                voice: String::new(),
                character: Some(character),
                volume: Volume::new(100).unwrap(),
            },
        )
    };
    for (family, contract, source_rate) in [
        ("silero-tts", VendorWorkerContract::Silero, 48000),
        ("fish-speech-1.5", VendorWorkerContract::FishSpeech, 44100),
        ("f5-tts", VendorWorkerContract::F5, 24000),
        ("omnivoice", VendorWorkerContract::OmniVoice, 24000),
    ] {
        let revision = receipt(&receipts, family, "fixture", "tts").await;
        let model = SpeechModelReference::rust("fixture", &revision);
        assert!(native.validate_tts_conversion(&model, true).is_ok());
        assert!(native.validate_tts_conversion(&model, false).is_ok());
        owner
            .edit_checked::<SpeechSettings>(|speech| {
                speech.select_model(AiService::Tts, Some(model.clone()))?;
                speech.set_rvc_enabled(&model, true)
            })
            .unwrap();
        let claim = registry
            .claim(ServiceModel {
                service: AiService::Tts,
                model: model.clone().into(),
            })
            .unwrap();
        let session = IndexedSpeechSession::new(
            worker(&root.0, &exe, family, "fixture", contract).await,
            NativeRevisionChoice {
                model_id: "fixture".into(),
                manifest_sha256: [0xa; 32],
                backend: NativeBackend::Cpu,
            },
            family.into(),
            claim,
        );
        native
            .state
            .lock()
            .await
            .indexed_speech
            .insert(NativeSpeechKind::Tts, Arc::new(session));
        let converted = speak(CharacterId::Crazy).await.unwrap();
        assert_eq!(
            u32::from_le_bytes(converted.bytes[24..28].try_into().unwrap()),
            40000
        );
        assert_eq!(
            i16::from_le_bytes(converted.bytes[44..46].try_into().unwrap()),
            111
        );
        let selected_set = owner.snapshot_all().unwrap().values.speech.voice_set.clone();
        owner
            .edit_checked::<SpeechSettings>(|speech| {
                if family == "silero-tts" {
                    speech.voice_set = None;
                }
                speech.set_rvc_enabled(&model, false)
            })
            .unwrap();
        let direct = speak(CharacterId::Crazy).await.unwrap();
        assert_eq!(
            u32::from_le_bytes(direct.bytes[24..28].try_into().unwrap()),
            source_rate
        );
        owner
            .edit_checked::<SpeechSettings>(|speech| {
                speech.voice_set = selected_set;
                speech.set_rvc_enabled(&model, true)
            })
            .unwrap();
        if family != "omnivoice" {
            native
                .state
                .lock()
                .await
                .indexed_speech
                .remove(&NativeSpeechKind::Tts)
                .unwrap()
                .stop()
                .await
                .unwrap();
        } else {
            let kind = speak(CharacterId::Kind).await.unwrap();
            assert_eq!(
                i16::from_le_bytes(kind.bytes[44..46].try_into().unwrap()),
                222
            );
            let crazy = speak(CharacterId::Crazy).await.unwrap();
            assert_eq!(
                i16::from_le_bytes(crazy.bytes[44..46].try_into().unwrap()),
                111
            );
            owner
                .edit_checked::<SpeechSettings>(|speech| speech.set_rvc_enabled(&model, false))
                .unwrap();
            native.reconcile_rvc().await;
            assert!(native.rvc.lock().await.is_none());
            assert!(
                registry
                    .active(AiService::VoiceConversion)
                    .unwrap()
                    .is_none()
            );
        }
    }
    let log = fs::read_to_string(root.0.join("rvc-v2.log")).unwrap();
    assert_eq!(log.lines().filter(|line| *line == "start").count(), 1);
    assert_eq!(log.lines().filter(|line| *line == "load").count(), 1);
    assert_eq!(log.lines().filter(|line| *line == "set_voice").count(), 2);
    assert_eq!(log.lines().filter(|line| *line == "warmup").count(), 3);
    for rate in [24000, 44100, 48000] {
        assert!(log.contains(&format!("input_rate:{rate}")));
    }
    assert!(log.contains("shutdown"));
    let selected = owner
        .snapshot_all()
        .unwrap()
        .values
        .speech
        .tts_model
        .clone()
        .unwrap();
    owner
        .edit_checked::<SpeechSettings>(|speech| speech.set_rvc_enabled(&selected, true))
        .unwrap();
    let claim = registry
        .claim(ServiceModel {
            service: AiService::VoiceConversion,
            model: AiModelIdentity {
                model_id: rvc.model_id.clone(),
                implementation: WorkerImplementation::Rust,
                source: Some(NativeModelSource::from_key(&rvc.package_id)),
            },
        })
        .unwrap();
    *native.rvc.lock().await = Some(RvcSession::new(
        worker(
            &root.0,
            &exe,
            "rvc-v2",
            "rvc_fixture",
            VendorWorkerContract::Rvc,
        )
        .await,
        rvc,
        execution,
        voice,
        claim,
    ));
    assert!(
        speak(CharacterId::Cappie).await.is_err(),
        "RVC failure must not return the direct TTS audio"
    );
    assert!(native.rvc.lock().await.is_none());
    assert!(
        registry
            .active(AiService::VoiceConversion)
            .unwrap()
            .is_none()
    );
    native.shutdown().await;
}

#[tokio::test]
async fn manually_initialized_tts_is_retired_when_voice_is_disabled() {
    use crate::ai_runtime::live_speech::{LiveSpeechRuntime, watch_speech_settings};
    use crate::ai_runtime::runtime_status::RuntimePhase;
    use crate::audio::controller::SpeechSessionController;

    let root = FixtureRoot(std::env::temp_dir().join(format!("manual-tts-disable-{}", Uuid::new_v4())));
    fs::create_dir_all(&root.0).unwrap();
    let exe = root.0.join("worker");
    assert!(std::process::Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .args(["--edition=2024", concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/native_rvc_protocol_worker.rs"), "-o"])
        .arg(&exe).status().unwrap().success());

    let revision = "f5-tts".to_owned();
    let model = SpeechModelReference::rust("fixture", &revision);
    let mut initial = AppSettings::initial_profile();
    initial.speech.tts.enabled = true;
    initial.speech.tts.backend = TtsBackend::Local;
    initial.speech.tts.local_auto_load = false;
    initial.speech.select_model(AiService::Tts, Some(model.clone())).unwrap();
    let settings = SettingsLifecycle::prepare(SettingsConfig {
        source: SettingsSource::initial(initial),
        repository: Arc::new(MemorySettingsRepository::new()),
    }).await.unwrap();
    let owner = settings.owner();
    let registry = ServiceWorkerRegistry::new();
    let native = AiHubNativeService::with_profile_settings(
        root.0.clone(), registry.clone(), InstallationOwner::new(root.0.join("AIData")), Some(owner.clone()),
    );
    let claim = registry.claim(ServiceModel { service: AiService::Tts, model: model.into() }).unwrap();
    let session = IndexedSpeechSession::new(
        worker(&root.0, &exe, "f5-tts", "fixture", VendorWorkerContract::F5).await,
        NativeRevisionChoice {
            model_id: "fixture".into(),
            manifest_sha256: [0xa; 32],
            backend: NativeBackend::Cpu,
        },
        "f5-tts".into(), claim,
    );
    native.state.lock().await.indexed_speech.insert(NativeSpeechKind::Tts, Arc::new(session));
    let live = Arc::new(LiveSpeechRuntime::new(native.clone(), registry.clone()));
    let mut observed = live.observe();
    let stop = CancellationToken::new();
    let task = tokio::spawn(watch_speech_settings(
        live, owner.clone(), Arc::new(Mutex::new(SpeechSessionController::default())),
        owner.subscribe(), stop.clone(),
    ));
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if observed.borrow_and_update().service(AiService::Tts).phase == RuntimePhase::ModelReady { break; }
            observed.changed().await.unwrap();
        }
    }).await.unwrap();
    assert!(registry.active(AiService::Tts).unwrap().is_some());
    owner.edit_checked::<SpeechSettings>(|speech| { speech.tts.enabled = false; Ok(()) }).unwrap();
    tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            if observed.borrow_and_update().service(AiService::Tts).phase == RuntimePhase::Stopped { break; }
            observed.changed().await.unwrap();
        }
    }).await.unwrap();
    assert!(registry.active(AiService::Tts).unwrap().is_none());
    assert!(!native.state.lock().await.indexed_speech.contains_key(&NativeSpeechKind::Tts));
    assert!(fs::read_to_string(root.0.join("f5-tts.log")).unwrap().contains("shutdown"));
    stop.cancel();
    task.await.unwrap();
    native.shutdown().await;
}
