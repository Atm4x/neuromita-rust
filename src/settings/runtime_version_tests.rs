use super::*;
use crate::ai_contract::{
    AiService::{Asr, Tts},
    NativeBackend, PciAddress, VoiceSetReference,
};

async fn settings() -> SettingsLifecycle {
    SettingsLifecycle::prepare(SettingsConfig {
        source: SettingsSource::initial(AppSettings::initial_profile()),
        repository: Arc::new(MemorySettingsRepository::new()),
    })
    .await
    .unwrap()
}

fn gpu(bus: u8) -> WorkerExecutionPreference {
    WorkerExecutionPreference {
        backend: NativeBackend::Cuda,
        gpu: Some(WorkerGpuIdentity {
            pci_address: PciAddress {
                domain: 0,
                bus,
                device: 0,
                function: 0,
            },
            vendor_id: 0x10de,
            device_id: 0x2684,
        }),
    }
}

fn save(
    owner: &SettingsOwner,
    revision: u64,
    package: &str,
    model: &str,
    bus: u8,
) -> Result<(), SettingsError> {
    owner.commit_worker_configuration(
        revision,
        package,
        model,
        Some(gpu(bus)),
        vec![WorkerInferenceEdit::Parameter(
            InferenceParameter::Steps,
            20,
        )],
        WorkerConversionCommit::default(),
    )
}

#[tokio::test]
async fn asr_device_epoch_ignores_unrelated_revisions_and_detects_coalesced_switches() {
    let lifecycle = settings().await;
    let owner = lifecycle.owner();
    let mut devices = owner.observe_asr_device();
    let initial = devices.borrow_and_update().clone();
    assert_eq!(initial.epoch, 0);
    owner
        .edit::<InterfaceSettings>(|s| s.language = Language::English)
        .unwrap();
    owner
        .edit::<SpeechSettings>(|s| s.asr.pause_while_speaking = !s.asr.pause_while_speaking)
        .unwrap();
    owner
        .commit_speech_selection_since(
            0,
            Asr,
            Some(SpeechModelReference::rust("fixture", "gigaam-v3")),
            None,
        )
        .unwrap();
    owner.request_save().unwrap();
    lifecycle.persist().await.unwrap();
    assert!(!devices.has_changed().unwrap());
    assert_eq!(*devices.borrow(), initial);

    owner
        .edit::<SpeechSettings>(|s| {
            s.asr.audio_backend = "pulse".into();
            s.asr.device_id = "fixture".into();
        })
        .unwrap();
    let selected = devices.borrow_and_update().clone();
    assert_eq!(selected.epoch, 1);
    assert_eq!(selected.audio_backend, "pulse");
    assert_eq!(selected.device_id, "fixture");
    for id in ["other", "fixture"] {
        owner
            .edit::<SpeechSettings>(|s| s.asr.device_id = id.into())
            .unwrap();
    }
    let returned = devices.borrow_and_update().clone();
    assert_eq!(returned.device_id, selected.device_id);
    assert_eq!(returned.epoch, selected.epoch + 2);
    owner
        .edit::<SpeechSettings>(|s| s.asr.audio_backend = "alsa".into())
        .unwrap();
    assert_eq!(devices.borrow_and_update().epoch, 4);
    owner
        .edit::<SpeechSettings>(|s| s.asr.audio_backend = "alsa".into())
        .unwrap();
    assert!(
        owner
            .edit::<SpeechSettings>(|s| s.asr.device_id = "x".repeat(513))
            .is_err()
    );
    assert!(!devices.has_changed().unwrap());
    owner.close();
    assert!(devices.has_changed().unwrap());
    assert!(devices.borrow().closed);
    assert_eq!(devices.borrow().epoch, 4);
}

#[tokio::test]
async fn worker_recipe_preserves_independent_asr_edits_and_rejects_stale_asr_drafts() {
    let lifecycle = settings().await;
    let owner = lifecycle.owner();
    owner
        .commit_speech_selection_since(
            0,
            Asr,
            Some(SpeechModelReference::rust("fixture", "gigaam-v3")),
            None,
        )
        .unwrap();
    owner
        .enable_asr_at(owner.snapshot_all().unwrap().revision)
        .unwrap();
    let (plan, before) = owner.worker_recipe_snapshot().unwrap();
    let (mut prefs, epoch) = owner.asr_policy();
    prefs.pause_while_speaking = !prefs.pause_while_speaking;
    prefs.instant_send = !prefs.instant_send;
    prefs.device_id = "fixture".into();
    owner
        .commit_asr_preferences(Some(before.revision), prefs.clone(), None, None)
        .unwrap();
    let (current, edited) = owner.worker_recipe_snapshot().unwrap();
    assert_eq!(current, plan);
    assert!(edited.revision > before.revision);
    assert_eq!(owner.asr_policy(), (prefs.clone(), epoch + 1));
    assert!(matches!(
        owner.commit_asr_preferences(
            Some(before.revision),
            before.values.speech.asr.clone(),
            None,
            None,
        ),
        Err(SettingsError::Conflict { .. })
    ));
    assert!(matches!(
        owner.commit_worker_installation(plan, |s| s.set("bad/id".into(), "m".into(), gpu(1))),
        Err(SettingsError::Validation(_))
    ));
    assert!(Arc::ptr_eq(&edited, &owner.snapshot_all().unwrap()));
    owner
        .commit_worker_installation(plan, |s| {
            s.set("f5-tts".into(), "f5_tts_ru".into(), gpu(1));
        })
        .unwrap();
    assert_eq!(owner.asr_policy(), (prefs.clone(), epoch + 1));
    prefs.merge_chat = !prefs.merge_chat;
    owner
        .commit_asr_preferences(Some(edited.revision), prefs.clone(), None, None)
        .unwrap();
    lifecycle.persist().await.unwrap();
    let saved = lifecycle.repository.load().unwrap().settings;
    assert_eq!(saved.speech.asr, prefs);
    assert_eq!(
        saved
            .native_workers
            .for_package("f5-tts")
            .unwrap()
            .get("f5_tts_ru"),
        Some(&gpu(1))
    );
    assert!(matches!(
        owner.commit_worker_installation(plan, |_| panic!("execution already changed")),
        Err(SettingsError::Conflict { .. })
    ));
}

#[tokio::test]
async fn worker_recipe_fences_asr_model_and_enablement_even_after_aba() {
    let lifecycle = settings().await;
    let owner = lifecycle.owner();
    let model = |id: &str| Some(SpeechModelReference::rust(id, "gigaam-v3"));
    let initial = owner.snapshot_all().unwrap().revision;
    assert!(matches!(
        owner.enable_asr_at(initial),
        Err(SettingsError::Validation(_))
    ));
    owner
        .commit_speech_selection_since(initial, Asr, model("first"), None)
        .unwrap();
    let assert_stale = |plan| {
        assert!(owner.worker_recipe_snapshot().unwrap().0 > plan);
        assert!(matches!(
            owner.commit_worker_installation(plan, |_| panic!("stale recipe")),
            Err(SettingsError::Conflict { .. })
        ));
    };
    let (plan, original) = owner.worker_recipe_snapshot().unwrap();
    for enabled in [true, false] {
        let (mut prefs, _) = owner.asr_policy();
        prefs.pause_while_speaking = !prefs.pause_while_speaking;
        owner
            .commit_asr_preferences(None, prefs, None, Some(enabled))
            .unwrap();
        assert_stale(plan);
    }
    assert_eq!(
        owner.snapshot_all().unwrap().values.speech,
        original.values.speech
    );
    let (plan, _) = owner.worker_recipe_snapshot().unwrap();
    for id in ["second", "first"] {
        let base = owner.snapshot_all().unwrap().revision;
        owner
            .commit_speech_selection_since(base, Asr, model(id), None)
            .unwrap();
        assert_stale(plan);
    }
    assert_eq!(
        owner.snapshot_all().unwrap().values.speech,
        original.values.speech
    );
}

#[tokio::test]
async fn worker_recipe_keeps_rvc_conflicts_across_independent_asr_edits() {
    let lifecycle = settings().await;
    let owner = lifecycle.owner();
    let target = SpeechModelReference::rust("shared", "f5-tts");
    let (plan, before) = owner.worker_recipe_snapshot().unwrap();
    owner
        .commit_tts_conversion(before.revision, &target, true)
        .unwrap();
    let (changed, enabled) = owner.worker_recipe_snapshot().unwrap();
    assert!(changed > plan);
    owner
        .edit::<SpeechSettings>(|s| s.asr.pause_while_speaking = !s.asr.pause_while_speaking)
        .unwrap();
    assert_eq!(owner.worker_recipe_snapshot().unwrap().0, changed);
    owner
        .commit_tts_conversion(enabled.revision, &target, false)
        .unwrap();
    assert!(matches!(
        owner.commit_worker_installation(plan, |_| panic!("RVC changed and reverted")),
        Err(SettingsError::Conflict { .. })
    ));
}

#[tokio::test]
async fn clearing_asr_fences_enabled_aba_without_blocking_a_model_switch() {
    let lifecycle = settings().await;
    let owner = lifecycle.owner();
    let model = |id: &str| Some(SpeechModelReference::rust(id, "gigaam-v3"));
    owner
        .commit_speech_selection_since(0, Asr, model("first"), None)
        .unwrap();
    let base = owner.snapshot_all().unwrap().revision;
    for enabled in [true, false] {
        owner
            .edit::<SpeechSettings>(|s| s.asr.enabled = enabled)
            .unwrap();
        assert!(matches!(
            owner.commit_speech_selection_since(base, Asr, None, None),
            Err(SettingsError::Conflict { .. })
        ));
    }
    owner
        .commit_speech_selection_since(base, Asr, model("second"), None)
        .unwrap();
    let current = owner.snapshot_all().unwrap();
    assert_eq!(current.values.speech.asr_model, model("second"));
    assert!(!current.values.speech.asr.enabled);
}

#[tokio::test]
async fn inactive_rvc_merges_across_asr_and_other_profiles_but_fences_target_aba() {
    let lifecycle = settings().await;
    let owner = lifecycle.owner();
    let live = SpeechModelReference::rust("live", "silero-tts");
    let a = SpeechModelReference::rust("voice", "f5-tts");
    let b = SpeechModelReference::rust("voice", "omnivoice");
    let engine = |id: &str| InstalledWorkerReference {
        package_id: "rvc-v2".into(),
        model_id: id.into(),
    };
    let revision = || owner.snapshot_all().unwrap().revision;
    owner
        .commit_speech_selection_since(0, Tts, Some(live.clone()), None)
        .unwrap();
    let base = revision();
    owner
        .edit::<SpeechSettings>(|s| s.asr.device_id = "mic".into())
        .unwrap();
    owner
        .commit_rvc_selection(base, Some(&a), &engine("a"), None)
        .unwrap();
    owner
        .commit_worker_configuration(
            base,
            "omnivoice",
            "voice",
            None,
            vec![],
            WorkerConversionCommit {
                edits: vec![],
                rvc_selection: Some((engine("b"), None)),
            },
        )
        .unwrap();
    let selected = revision();
    for id in ["other", "a"] {
        owner
            .commit_rvc_selection(revision(), Some(&a), &engine(id), None)
            .unwrap();
    }
    assert!(matches!(
        owner.commit_rvc_selection(selected, Some(&a), &engine("stale"), None),
        Err(SettingsError::Conflict { .. })
    ));
    owner
        .edit::<SpeechSettings>(|s| s.tts.default_voice_id = "live-voice".into())
        .unwrap();
    owner
        .commit_rvc_selection(selected, Some(&b), &engine("updated"), None)
        .unwrap();
    let current = owner.snapshot_all().unwrap();
    let speech = &current.values.speech;
    assert_eq!(speech.asr.device_id, "mic");
    assert_eq!(speech.tts_model, Some(live));
    assert_eq!(speech.rvc_model, None);
    assert_eq!(speech.conversion_for(Some(&a)), Some(&engine("a")));
    assert_eq!(speech.conversion_for(Some(&b)), Some(&engine("updated")));
}

#[tokio::test]
async fn new_inactive_rvc_fences_inherited_voice_aba_before_worker_commit() {
    let lifecycle = settings().await;
    let owner = lifecycle.owner();
    let base = owner.snapshot_all().unwrap();
    let initial = &base.values.speech.tts.default_voice_id;
    for id in ["other", initial.as_str()] {
        owner
            .edit::<SpeechSettings>(|s| s.tts.default_voice_id = id.into())
            .unwrap();
    }
    let engine = InstalledWorkerReference {
        package_id: "rvc-v2".into(),
        model_id: "engine".into(),
    };
    assert!(matches!(
        owner.commit_worker_configuration(
            base.revision,
            "f5-tts",
            "voice",
            Some(gpu(1)),
            vec![],
            WorkerConversionCommit {
                edits: vec![],
                rvc_selection: Some((engine, None)),
            },
        ),
        Err(SettingsError::Conflict { .. })
    ));
    assert_eq!(owner.snapshot_all().unwrap().values, base.values);
}

#[tokio::test]
async fn execution_and_inference_only_commits_share_the_target_version() {
    let lifecycle = settings().await;
    let owner = lifecycle.owner();
    let execution = |revision, bus| {
        owner.commit_worker_configuration(
            revision,
            "f5-tts",
            "voice",
            Some(gpu(bus)),
            vec![],
            WorkerConversionCommit::default(),
        )
    };
    let inference = |revision, steps| {
        owner.commit_worker_configuration(
            revision,
            "f5-tts",
            "voice",
            None,
            vec![WorkerInferenceEdit::Parameter(
                InferenceParameter::Steps,
                steps,
            )],
            WorkerConversionCommit::default(),
        )
    };
    let start = owner.snapshot_all().unwrap().revision;
    owner
        .edit::<InterfaceSettings>(|s| s.language = Language::English)
        .unwrap();
    execution(start, 1).unwrap();
    assert!(matches!(
        inference(start, 25),
        Err(SettingsError::Conflict { .. })
    ));
    let ready = owner.snapshot_all().unwrap().revision;
    save(&owner, ready, "f5-tts", "another", 3).unwrap();
    inference(ready, 16).unwrap();
    assert!(matches!(
        execution(ready, 2),
        Err(SettingsError::Conflict { .. })
    ));
    let current = owner.snapshot_all().unwrap();
    assert_eq!(current.values.interface.language, Language::English);
    assert_eq!(
        current.values.native_workers.for_package("f5-tts").unwrap()["voice"],
        gpu(1)
    );
    assert_eq!(
        current
            .values
            .worker_inference
            .options("f5-tts", "voice")
            .value(InferenceParameter::Steps),
        16
    );
}

#[tokio::test]
async fn rvc_revalidation_detects_engine_and_gpu_aba_even_for_an_unchanged_choice() {
    let lifecycle = settings().await;
    let owner = lifecycle.owner();
    let engine = |id: &str| InstalledWorkerReference {
        model_id: id.into(),
        package_id: "rvc-v2".into(),
    };
    let first = engine("first");
    let second = engine("second");
    let revision = || owner.snapshot_all().unwrap().revision;
    let start = revision();
    owner
        .edit::<InterfaceSettings>(|s| s.language = Language::English)
        .unwrap();
    owner
        .edit::<SpeechSettings>(|s| s.asr.device_id = "fixture".into())
        .unwrap();
    owner
        .commit_rvc_selection(start, None, &first, Some(gpu(1)))
        .unwrap();
    let selected = revision();
    owner
        .commit_rvc_selection(selected, None, &first, None)
        .unwrap();
    assert_eq!(revision(), selected);
    owner
        .commit_rvc_selection(selected, None, &second, None)
        .unwrap();
    owner
        .commit_rvc_selection(revision(), None, &first, None)
        .unwrap();
    assert!(matches!(
        owner.commit_rvc_selection(selected, None, &first, None),
        Err(SettingsError::Conflict { .. })
    ));
    let restored = revision();
    for bus in [2, 1] {
        owner
            .edit::<NativeWorkerSettings>(|s| {
                s.set(first.package_id.clone(), first.model_id.clone(), gpu(bus))
            })
            .unwrap();
    }
    assert!(matches!(
        owner.commit_rvc_selection(restored, None, &first, None),
        Err(SettingsError::Conflict { .. })
    ));
    assert_eq!(revision(), restored + 2);
}

#[tokio::test]
async fn knowledge_commit_fences_embedding_reranker_and_selection_aba_independently() {
    let lifecycle = settings().await;
    let owner = lifecycle.owner();
    let model = |id: &str| InstalledWorkerReference {
        package_id: "semantic".into(),
        model_id: id.into(),
    };
    let selection = NativeKnowledgeSelection {
        embedding: model("embedding"),
        cache_entries: 128,
        fusion: crate::retrieval_contract::FusionMode::VectorOnly,
        reranker: Some(NativeRerankerSelection {
            model: model("reranker"),
            weight_per_mille: 500,
            limit: 8,
        }),
    };
    let revision = || owner.snapshot_all().unwrap().revision;
    for id in ["embedding", "reranker"] {
        let before = revision();
        owner
            .check_knowledge_selection(before, Some(&selection))
            .unwrap();
        owner
            .edit::<NativeWorkerSettings>(|s| s.set("semantic".into(), id.into(), gpu(1)))
            .unwrap();
        assert!(matches!(
            owner.commit_native_knowledge(before, Some(&selection)),
            Err(SettingsError::Conflict { .. })
        ));
        assert!(
            owner
                .snapshot_all()
                .unwrap()
                .values
                .native_knowledge
                .0
                .is_none()
        );
    }
    let before = revision();
    owner
        .edit::<InterfaceSettings>(|s| s.language = Language::English)
        .unwrap();
    save(&owner, before, "f5-tts", "embedding", 2).unwrap();
    owner
        .commit_native_knowledge(before, Some(&selection))
        .unwrap();
    let selected = revision();
    owner.commit_native_knowledge(selected, None).unwrap();
    owner
        .commit_native_knowledge(revision(), Some(&selection))
        .unwrap();
    assert!(matches!(
        owner.check_knowledge_selection(selected, None),
        Err(SettingsError::Conflict { .. })
    ));
    assert!(matches!(
        owner.commit_native_knowledge(selected, None),
        Err(SettingsError::Conflict { .. })
    ));
    let current = owner.snapshot_all().unwrap();
    assert_eq!(current.values.native_knowledge.0, Some(selection));
    assert_eq!(current.values.interface.language, Language::English);
}

#[tokio::test]
async fn gpu_and_inference_merge_across_language_packages_and_models() {
    let lifecycle = settings().await;
    let owner = lifecycle.owner();
    let revision = owner.snapshot_all().unwrap().revision;
    owner
        .edit::<InterfaceSettings>(|s| s.language = Language::English)
        .unwrap();
    save(&owner, revision, "omnivoice", "shared", 1).unwrap();
    save(&owner, revision, "f5-tts", "other", 2).unwrap();
    save(&owner, revision, "f5-tts", "shared", 3).unwrap();
    lifecycle.persist().await.unwrap();
    let saved = lifecycle.repository.load().unwrap();
    assert_eq!(saved.revision, revision + 4);
    assert_eq!(saved.settings.interface.language, Language::English);
    for (package, model, bus) in [
        ("omnivoice", "shared", 1),
        ("f5-tts", "other", 2),
        ("f5-tts", "shared", 3),
    ] {
        assert_eq!(
            saved
                .settings
                .native_workers
                .for_package(package)
                .unwrap()
                .get(model),
            Some(&gpu(bus))
        );
        assert_eq!(
            saved
                .settings
                .worker_inference
                .options(package, model)
                .value(InferenceParameter::Steps),
            20
        );
    }
}

#[tokio::test]
async fn gpu_aba_and_removal_fence_selection_and_entire_worker_draft() {
    let lifecycle = settings().await;
    let owner = lifecycle.owner();
    let target = SpeechModelReference::rust("shared", "f5-tts");
    let empty = owner.snapshot::<NativeWorkerSettings>().unwrap();
    let bind = |bus| {
        owner
            .edit::<NativeWorkerSettings>(|s| s.set("f5-tts".into(), "shared".into(), gpu(bus)))
            .unwrap()
    };
    let first = bind(1);
    bind(2);
    let restored = bind(1);
    assert_eq!(first.value, restored.value);
    assert!(matches!(
        owner.commit_speech_selection_since(first.revision, Tts, Some(target.clone()), None),
        Err(SettingsError::Conflict { .. })
    ));
    assert!(matches!(
        save(&owner, first.revision, "f5-tts", "shared", 3),
        Err(SettingsError::Conflict { .. })
    ));
    let removed = owner.replace(restored.revision, empty.value).unwrap();
    assert!(matches!(
        owner.commit_speech_selection_since(
            empty.revision,
            Tts,
            Some(target),
            Some(("f5-tts".into(), gpu(3)))
        ),
        Err(SettingsError::Conflict { .. })
    ));
    let snapshot = owner.snapshot_all().unwrap();
    assert_eq!(snapshot.revision, removed.revision);
    assert_eq!(
        snapshot.values.worker_inference,
        WorkerInferenceSettings::default()
    );
    assert_eq!(
        snapshot.values.native_workers,
        NativeWorkerSettings::default()
    );
    assert!(snapshot.values.speech.tts_model.is_none());
}

#[tokio::test]
async fn active_model_aba_blocks_gpu_voice_and_conversion_but_not_other_services() {
    let lifecycle = settings().await;
    let owner = lifecycle.owner();
    let target = SpeechModelReference::rust("shared", "f5-tts");
    let other = SpeechModelReference::rust("shared", "omnivoice");
    let start = owner.snapshot_all().unwrap().revision;
    owner
        .commit_speech_selection_since(start, Tts, Some(target.clone()), None)
        .unwrap();
    let base = owner.snapshot_all().unwrap().revision;
    owner
        .edit::<InterfaceSettings>(|s| s.language = Language::English)
        .unwrap();
    owner
        .commit_speech_selection_since(base, Tts, Some(other.clone()), None)
        .unwrap();
    owner
        .commit_speech_selection_since(
            owner.snapshot_all().unwrap().revision,
            Tts,
            Some(target.clone()),
            None,
        )
        .unwrap();
    assert!(matches!(
        save(&owner, base, "f5-tts", "shared", 1),
        Err(SettingsError::Conflict { .. })
    ));
    assert!(matches!(
        owner.commit_tts_conversion(base, &target, true),
        Err(SettingsError::Conflict { .. })
    ));
    assert!(matches!(
        owner.commit_voice_set(base, None),
        Err(SettingsError::Conflict { .. })
    ));
    assert!(matches!(
        owner.commit_speech_selection_since(base, Tts, Some(other), None),
        Err(SettingsError::Conflict { .. })
    ));
    let asr = SpeechModelReference::rust("shared", "gigaam-v3");
    owner
        .commit_speech_selection_since(
            base,
            Asr,
            Some(asr.clone()),
            Some(("gigaam-v3".into(), gpu(2))),
        )
        .unwrap();
    let current = owner.snapshot_all().unwrap();
    assert_eq!(current.values.speech.asr_model, Some(asr));
    assert_eq!(current.values.speech.tts_model, Some(target));
    assert_eq!(current.values.interface.language, Language::English);
    assert!(
        current
            .values
            .native_workers
            .for_package("f5-tts")
            .is_none()
    );
}

#[tokio::test]
async fn voice_set_revision_and_rvc_gpu_fence_only_dependent_edits() {
    let lifecycle = settings().await;
    let owner = lifecycle.owner();
    let model = SpeechModelReference::rust("shared", "f5-tts");
    let base = owner.snapshot_all().unwrap().revision;
    owner
        .commit_speech_selection_since(base, Tts, Some(model.clone()), None)
        .unwrap();
    let revision = owner.snapshot_all().unwrap().revision;
    let voices = |pin: &str| {
        Some(VoiceSetReference {
            id: "primary".into(),
            revision: pin.repeat(64),
        })
    };
    owner.commit_voice_set(revision, voices("a")).unwrap();
    let selected = owner.snapshot_all().unwrap().revision;
    owner.commit_voice_set(selected, voices("b")).unwrap();
    owner
        .commit_voice_set(owner.snapshot_all().unwrap().revision, voices("a"))
        .unwrap();
    assert!(matches!(
        owner.commit_voice_set(selected, None),
        Err(SettingsError::Conflict { .. })
    ));
    let engine = InstalledWorkerReference {
        model_id: "rvc_v2".into(),
        package_id: "rvc-v2".into(),
    };
    owner
        .edit::<NativeWorkerSettings>(|s| {
            s.set(engine.package_id.clone(), engine.model_id.clone(), gpu(1))
        })
        .unwrap();
    let conversion = WorkerConversionCommit {
        edits: vec![WorkerVoiceConversionEdit {
            model: model.clone(),
            enabled: true,
        }],
        rvc_selection: Some((engine, Some(gpu(2)))),
    };
    assert!(matches!(
        owner.commit_worker_configuration(
            revision,
            "f5-tts",
            "shared",
            Some(gpu(3)),
            vec![],
            conversion
        ),
        Err(SettingsError::Conflict { .. })
    ));
    save(&owner, revision, "f5-tts", "shared", 3).unwrap();
    let snapshot = owner.snapshot_all().unwrap();
    assert!(!snapshot.values.speech.rvc_enabled_for(&model));
    assert_eq!(snapshot.values.speech.voice_set, voices("a"));
    assert_eq!(
        snapshot
            .values
            .native_workers
            .for_package("rvc-v2")
            .unwrap()
            .get("rvc_v2"),
        Some(&gpu(1))
    );
}
