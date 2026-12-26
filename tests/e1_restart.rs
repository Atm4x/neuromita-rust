use neuromita::{
    audio::segment::SpeechSegment,
    music::{
        BeatBackend, BeatCache,
        batch::BatchError,
        runtime::{BeatRuntime, MusicJob},
    },
    portable::PortableDataRoot,
    updater::{
        UpdateAsset, UpdateStager,
        activation::{RecoveryOutcome, SingleFileActivator},
    },
};
use std::{cell::Cell, fs, path::PathBuf};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("nm-e1-{}", Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn e1_restarted_index_reuses_only_completed_files_under_a_new_request() {
    let root = Scratch::new();
    let input = root.0.join("input");
    fs::create_dir(&input).unwrap();
    for (name, period) in [("a.wav", 8000), ("b.wav", 6400)] {
        let samples = (0..96_000)
            .map(|i| if i > 0 && i % period < 160 { 20_000 } else { 0 })
            .collect();
        fs::write(
            input.join(name),
            SpeechSegment { samples }.as_wav().unwrap(),
        )
        .unwrap();
    }
    let job = MusicJob {
        request_id: "first",
        track_name: "index",
        audio_path: "input",
        stream: false,
        min_confidence: 0.0,
        backend: BeatBackend::Dsp,
        enabled: true,
    };
    let reopen = || BeatRuntime::new(BeatCache::new(root.0.join("cache")));
    let stop = Cell::new(false);
    let result = reopen().index_wav_directory(&input, &job, &|| stop.get(), |summary| {
        assert_eq!(summary.generated, 1);
        stop.set(true);
    });
    assert!(matches!(result, Err(BatchError::Cancelled)));
    let next = MusicJob {
        request_id: "next",
        ..job
    };
    let summary = reopen()
        .index_wav_directory(&input, &next, &|| false, |_| {})
        .unwrap();
    assert_eq!(summary.scanned, 2);
    assert_eq!(summary.cache_hits, 1);
    assert_eq!(summary.generated, 1);
    assert_eq!(summary.failed, 0);
}

#[tokio::test]
async fn e1_verified_update_resumes_from_prepared_and_keeps_health_fence() {
    use ring::digest::{SHA256, digest};

    let root = Scratch::new();
    let profile = root.0.join("UserData");
    let staged = profile.join("updates/staged");
    fs::create_dir_all(&staged).unwrap();
    let target = root.0.join("neuromita.exe");
    fs::write(&target, b"old").unwrap();
    let payload = b"new version";
    let hash = digest(&SHA256, payload)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let asset = UpdateAsset::new(
        "neuromita.exe",
        "https://example.invalid/update",
        payload.len() as u64,
        &format!("sha256:{hash}"),
    )
    .unwrap();
    fs::write(staged.join(format!("sha256-{hash}.artifact")), payload).unwrap();
    let data = PortableDataRoot::resolve(Some(&profile)).unwrap();
    let artifact = UpdateStager::new(&data)
        .unwrap()
        .stage(&asset, &CancellationToken::new())
        .await
        .unwrap();
    assert!(artifact.reused());
    let reopen = || SingleFileActivator::new(&root.0, &data, "neuromita.exe").unwrap();
    reopen().prepare(&asset, &artifact).unwrap();
    let nonce = Uuid::new_v4();
    reopen().arm_health_check(nonce).unwrap();
    assert_eq!(reopen().recover().unwrap(), RecoveryOutcome::Prepared);
    for _ in 0..2 {
        assert_eq!(
            reopen().apply_or_resume().unwrap(),
            RecoveryOutcome::AwaitingHealth
        );
        assert_eq!(fs::read(&target).unwrap(), payload);
    }
    assert!(reopen().complete_health_check(Uuid::new_v4()).is_err());
    reopen().complete_health_check(nonce).unwrap();
    assert_eq!(reopen().recover().unwrap(), RecoveryOutcome::NoTransaction);
}
