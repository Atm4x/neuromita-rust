use super::*;
use crate::ai_contract::{NativeBackend, NativeFileRef, TensorRtRuntime};
use crate::generation_contract::ToolSettings;

async fn settings() -> SettingsLifecycle {
    SettingsLifecycle::prepare(SettingsConfig {
        source: SettingsSource::initial(AppSettings::initial_profile()),
        repository: Arc::new(MemorySettingsRepository::new()),
    })
    .await
    .unwrap()
}

fn round_trip<T: SettingsSection>(owner: &SettingsOwner, edit: impl FnOnce(&mut T)) {
    let original = owner.snapshot::<T>().unwrap();
    let changed = owner.edit_section::<T>(Some(0), edit).unwrap();
    assert_eq!(changed.revision, original.revision + 1);
    let restored = owner.replace(changed.revision, original.value).unwrap();
    assert_eq!(restored.revision, changed.revision + 1);
    assert!(matches!(
        owner.replace(original.revision, changed.value),
        Err(SettingsError::Conflict { .. })
    ));
}

#[tokio::test]
async fn section_drafts_share_a_base_and_fence_only_their_own_aba() {
    let lifecycle = settings().await;
    let owner = lifecycle.owner();
    let original = owner.snapshot_all().unwrap();
    round_trip::<OnboardingSettings>(&owner, |v| v.eula_accepted = !v.eula_accepted);
    round_trip::<VoiceSettings>(&owner, |v| v.in_game = !v.in_game);
    round_trip::<InterfaceSettings>(&owner, |v| v.hide_private = !v.hide_private);
    round_trip::<RemindersSettings>(&owner, |v| v.enabled = !v.enabled);
    round_trip::<MinigameSettings>(&owner, |v| v.chess = !v.chess);
    round_trip::<DialogueSettings>(&owner, |v| v.automatic = !v.automatic);
    round_trip::<MemorySettings>(&owner, |v| v.auto_forget = !v.auto_forget);
    round_trip::<HistoryGenerationSettings>(&owner, |v| v.search_memory = !v.search_memory);
    round_trip::<RetrievalProfiles>(&owner, |v| {
        v.0.insert("test".into(), HistoryGenerationSettings::default());
    });
    round_trip::<McpSettings>(&owner, |v| v.allow_write = !v.allow_write);
    round_trip::<RequestArchiveSettings>(&owner, |v| v.enabled = !v.enabled);
    round_trip::<LocalControlSettings>(&owner, |v| v.enabled = !v.enabled);
    round_trip::<GameLinkSettings>(&owner, |v| v.ignore_requests = !v.ignore_requests);
    round_trip::<ToolSettings>(&owner, |v| v.calculator = !v.calculator);
    round_trip::<CaptureSettings>(&owner, |v| v.screen_allowed = !v.screen_allowed);
    round_trip::<SpeechSettings>(&owner, |v| v.asr.device_id = "fixture".into());
    let before_beat = owner.snapshot_all().unwrap();
    assert!(matches!(
        owner.edit_section::<BeatSettings>(Some(0), |v| {
            v.enabled = true;
            v.media_root = None;
        }),
        Err(SettingsError::Validation(_))
    ));
    let rejected = owner.snapshot_all().unwrap();
    assert_eq!(rejected.revision, before_beat.revision);
    assert_eq!(rejected.values, before_beat.values);
    round_trip::<BeatSettings>(&owner, |v| {
        v.media_root = Some(std::env::current_dir().unwrap().join("music"));
        v.enabled = !v.enabled;
    });
    round_trip::<DocumentGenerationSettings>(&owner, |v| v.max_results = 2);
    round_trip::<NativeWorkerSettings>(&owner, |v| {
        v.set(
            "f5-tts".into(),
            "voice".into(),
            WorkerExecutionPreference {
                backend: NativeBackend::Cpu,
                gpu: None,
            },
        );
    });
    round_trip::<WorkerInferenceSettings>(&owner, |v| {
        v.edit(
            "f5-tts",
            "voice",
            WorkerInferenceEdit::Parameter(InferenceParameter::Steps, 20),
        )
        .unwrap();
    });
    let selection = NativeKnowledgeSelection {
        embedding: InstalledWorkerReference {
            package_id: "semantic".into(),
            model_id: "embedding".into(),
        },
        cache_entries: 128,
        fusion: crate::retrieval_contract::FusionMode::VectorOnly,
        reranker: None,
    };
    owner.commit_native_knowledge(0, Some(&selection)).unwrap();
    let selected = owner.snapshot_all().unwrap().revision;
    owner.commit_native_knowledge(selected, None).unwrap();
    assert!(matches!(
        owner.commit_native_knowledge(0, Some(&selection)),
        Err(SettingsError::Conflict { .. })
    ));
    round_trip::<TensorRtSettings>(&owner, |v| {
        let file = |path: &str| NativeFileRef {
            path: path.into(),
            size_bytes: 1,
            sha256: "a".repeat(64),
        };
        v.0 = Some(TensorRtRuntime {
            library: file("tensorrt_rtx.dll"),
            cuda_runtime: file("cudart64_12.dll"),
        });
    });
    assert_eq!(owner.snapshot_all().unwrap().values, original.values);
}

#[tokio::test]
async fn memory_profile_fences_each_owned_field_even_after_restore() {
    let lifecycle = settings().await;
    let owner = lifecycle.owner();
    owner
        .apply_memory_profile(0, MemoryProfile::Balanced)
        .unwrap();
    let edits: [fn(&mut AppSettings); 6] = [
        |v| v.history_generation.active_messages -= 1,
        |v| v.history_generation.limit_without_retrieval = false,
        |v| v.history_generation.max_results -= 1,
        |v| v.memory.active_capacity -= 1,
        |v| v.memory.prompt_fact_limit -= 1,
        |v| v.memory.prompt_char_limit -= 1,
    ];
    for edit in edits {
        let before = owner.snapshot_all().unwrap();
        owner.change(None, edit).unwrap();
        let restored = owner
            .change(None, |v| v.clone_from(&before.values))
            .unwrap();
        assert_eq!(restored.revision, before.revision + 2);
        assert!(matches!(
            owner.apply_memory_profile(before.revision, MemoryProfile::Large),
            Err(SettingsError::Conflict { .. })
        ));
        assert_eq!(owner.snapshot_all().unwrap().values, before.values);
    }
}

#[tokio::test]
async fn full_import_fences_even_local_only_section_aba() {
    let lifecycle = settings().await;
    let owner = lifecycle.owner();
    let transfer = owner.export().unwrap();
    round_trip::<McpSettings>(&owner, |v| v.allow_content = !v.allow_content);
    assert!(matches!(
        owner.import(0, transfer),
        Err(SettingsError::Conflict {
            expected: 0,
            actual: 2
        })
    ));
    assert_eq!(owner.snapshot_all().unwrap().revision, 2);
}
