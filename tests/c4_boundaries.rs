use std::{env, fs, path::PathBuf, process::Command, sync::Arc};

use neuromita::{
    settings::TtsPreferences, telegram_admin::TelegramAdmin, telegram_voice::DynamicTelegramVoice,
    voice,
};
use uuid::Uuid;

// Keep environment changes local to one child, including the sidecar override.
fn isolated(test: &str) -> Option<PathBuf> {
    const KEY: &str = "NEUROMITA_C4_FIXTURE";
    if let Some(root) = env::var_os(KEY) {
        let root = PathBuf::from(root);
        assert_eq!(env::temp_dir(), root);
        let script = env::var_os("NEUROMITA_TELEGRAM_SIDECAR").unwrap();
        assert_eq!(PathBuf::from(script), root.join("fixture.py"));
        fs::write(root.join("started"), test).unwrap();
        return Some(root);
    }
    let root = env::temp_dir().join(format!("c4-{}", Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    let child = Command::new(env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env(KEY, &root)
        .env("TMP", &root)
        .env("TEMP", &root)
        .env("TMPDIR", &root)
        .env("NEUROMITA_TELEGRAM_SIDECAR", root.join("fixture.py"))
        .output();
    let started = fs::read_to_string(root.join("started"));
    fs::remove_dir_all(&root).unwrap();
    let child = child.unwrap();
    assert!(
        child.status.success(),
        "{}{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
    assert_eq!(started.unwrap(), test);
    None
}

#[path = "../src/game_link/unity"]
mod game_link {
    mod voice_file;

    use super::*;
    use voice::{AudioArtifact, AudioFormat};
    use voice_file::VoiceFile;

    #[tokio::test]
    async fn c4_wav_write_refusal_cleanup_and_recovery() {
        let Some(root) = isolated("game_link::c4_wav_write_refusal_cleanup_and_recovery") else {
            return;
        };
        let directory = root.join("neuromita-unity-voice");
        let audio = AudioArtifact {
            format: AudioFormat::Wave,
            bytes: Arc::from(&b"RIFFfixture"[..]),
        };
        fs::write(&directory, b"occupied").unwrap();
        assert!(VoiceFile::stage(audio.clone()).await.is_err());
        assert_eq!(fs::read(&directory).unwrap(), b"occupied");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
        fs::remove_file(&directory).unwrap();

        let kept = VoiceFile::stage(audio.clone()).await.unwrap();
        let path = kept.path().to_owned();
        kept.publish();
        let cancelled = VoiceFile::stage(audio.clone()).await.unwrap();
        let discarded = cancelled.path().to_owned();
        drop(cancelled);
        assert!(!discarded.exists());
        assert_eq!(fs::read(path).unwrap(), &*audio.bytes);
        assert_eq!(fs::read_dir(directory).unwrap().count(), 1);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn c4_partial_write_leaves_no_wav() {
        let Some(root) = isolated("game_link::c4_partial_write_leaves_no_wav") else {
            return;
        };
        let limit = libc::rlimit {
            rlim_cur: 4,
            rlim_max: 4,
        };
        // SAFETY: this disposable child runs only this test. SIG_IGN makes the
        // write past the limit return EFBIG. The limit pointer lives through the call.
        unsafe {
            assert_ne!(libc::signal(libc::SIGXFSZ, libc::SIG_IGN), libc::SIG_ERR);
            assert_eq!(libc::setrlimit(libc::RLIMIT_FSIZE, &limit), 0);
        }
        let audio = AudioArtifact {
            format: AudioFormat::Wave,
            bytes: Arc::from(&b"RIFFfixture"[..]),
        };
        let Err(error) = VoiceFile::stage(audio).await else {
            panic!("partial WAV was accepted");
        };
        assert_eq!(error.raw_os_error(), Some(libc::EFBIG));
        let directory = root.join("neuromita-unity-voice");
        assert_eq!(fs::read_dir(directory).unwrap().count(), 0);
    }
}

const SIDECAR: &str = r#"
import json, sys
from pathlib import Path

root = Path(__file__).parent
connected = False
for line in sys.stdin:
    request = json.loads(line)
    op = request["op"]
    rid = request["request_id"]
    error = None
    result = {}
    with (root / "operations").open("a") as log:
        print(op, file=log)
    if op == "connect":
        assert Path(request["session"]).parent == root
        connected = True
        authorized = (root / "confirmed").exists()
        result = {"authorized": authorized}
    elif op == "request_code":
        result = {"requested": True}
    elif op == "sign_in":
        if request["code"] == "expired":
            error = "expired_code"
        else:
            result = {"password_required": True}
    elif op == "password":
        print(json.dumps({"request_id": rid - 1, "ok": True, "result": {"authorized": True}}))
        if request["password"] != "fixture-secret":
            error = "invalid_password"
        else:
            (root / "confirmed").touch()
            authorized = True
            result = {"authorized": True}
    elif op == "status":
        result = {"connected": connected and not (root / "offline").exists(),
                  "authorized": authorized}
    elif op == "disconnect":
        connected = False
        result = {"disconnected": True}
    else:
        raise AssertionError(op)
    print(json.dumps({"request_id": rid, "ok": error is None, "error": error, "result": result}),
          flush=True)
"#;

#[tokio::test]
async fn c4_two_factor_retry_reconnect_and_lost_transport() {
    let Some(root) = isolated("c4_two_factor_retry_reconnect_and_lost_transport") else {
        return;
    };
    fs::write(root.join("fixture.py"), SIDECAR).unwrap();
    let admin = TelegramAdmin::new(root.clone(), Arc::new(DynamicTelegramVoice::default()));
    let prefs = TtsPreferences {
        enabled: true,
        ..TtsPreferences::default()
    };
    let connect = || admin.connect("1", "fixture-hash", "fixture-phone", &prefs);
    let initial = connect().await.unwrap();
    assert_eq!(initial.status, "code_required");
    assert!(!initial.authorized && !initial.voice_active);
    assert!(admin.submit_password("too-early", &prefs).await.is_err());
    assert_eq!(
        admin.submit_code("expired", &prefs).await.unwrap().status,
        "code_expired_retry"
    );
    let challenge = admin.submit_code("fixture-code", &prefs).await.unwrap();
    assert_eq!(challenge.status, "password_required");
    assert!(admin.submit_code("duplicate", &prefs).await.is_err());
    assert_eq!(admin.snapshot().revision, challenge.revision);
    assert_eq!(
        admin.submit_password("wrong", &prefs).await.unwrap_err(),
        "InvalidPassword"
    );
    let rejected = admin.snapshot();
    assert_eq!(rejected.phase, 2);
    assert!(!rejected.authorized && !rejected.voice_active);

    let mut invalid = prefs.clone();
    invalid.telegram_service.clear();
    assert!(
        admin
            .submit_password("fixture-secret", &invalid)
            .await
            .is_err()
    );
    let failed = admin.snapshot();
    assert_eq!(failed.status, "voice_activation_failed");
    assert!(failed.authorized && !failed.voice_active);
    let active = admin.refresh_voice(&prefs).await.unwrap();
    assert!(active.authorized && active.voice_active);
    assert!(admin.submit_password("duplicate", &prefs).await.is_err());
    assert_eq!(admin.snapshot().revision, active.revision);
    let restored = connect().await.unwrap();
    assert!(restored.authorized && restored.voice_active);
    fs::write(root.join("offline"), []).unwrap();
    assert!(admin.refresh_voice(&prefs).await.is_err());
    let lost = admin.snapshot();
    assert!(!lost.authorized && !lost.voice_active);
    assert_eq!(admin.disconnect().await.phase, 0);
    let operations = fs::read_to_string(root.join("operations")).unwrap();
    assert_eq!(
        operations.lines().collect::<Vec<_>>(),
        [
            "connect",
            "request_code",
            "sign_in",
            "request_code",
            "sign_in",
            "password",
            "password",
            "status",
            "disconnect",
            "connect",
            "status",
            "disconnect",
        ]
    );
}
