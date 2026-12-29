use super::*;
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
struct Lab(PathBuf);
impl Lab {
    fn create() -> Self {
        let base = std::env::temp_dir().join(format!("窗口预设-{}", Uuid::new_v4().simple()));
        let src = base.join("source");
        fs::create_dir_all(&src).unwrap();
        fs::write(base.join("Cappie.json"),json!({"settings_dir":"source","data_dir":"sample-data","vision":"gemini","gemini_preset_id":"81"}).to_string()).unwrap();
        fs::write(src.join("settings.json"), r#"{"LAST_API_PRESET_ID":82}"#).unwrap();
        let presets = json!({"order":[82,"81",82,44],"presets":{
            "81":{"name":"相机预设","url":"https://api.teamorouter.com/v1","preferred_model":"gemini-test-vision","key":"fake-light-green-813","protocol_id":"openai_compatible_default"},
            "82":{"name":"旧测试","url":"https://api.deepseek.com/","default_model":"deepseek-sample","key":"fake-dark-blue-823","protocol_id":"openai_compatible_default"},
            "44":{"name":"未支持协议","url":"https://example.invalid","key":"non-secret","preferred_model":"old","protocol_id":"not-a-compatible-codec"}
        }});
        fs::write(src.join("api_presets.json"), presets.to_string()).unwrap();
        Self(base)
    }
}
impl Drop for Lab {
    fn drop(&mut self) {
        if self.0.parent() == Some(std::env::temp_dir().as_path())
            && self
                .0
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("窗口预设-")
        {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
#[cfg(windows)]
#[test]
fn compact_api_user_vault_preserves_original_and_commits_explicit_activation() {
    let l = Lab::create();
    let files = l.0.join("source/api_presets.json");
    let old = fs::read(&files).unwrap();
    let mut book = Book::open(&l.0).unwrap();
    let mut stale = Book::open(&l.0).unwrap();
    let cards = book.cards();
    assert_eq!(cards.len(), 2);
    assert!(cards[0].chat && cards[1].camera);
    assert_eq!(
        book.runtime("gemini").unwrap().chat.model(),
        "deepseek-sample"
    );
    let draft = Fields {
        name: "新测试".into(),
        url: "https://example.invalid/v1".into(),
        model: "unit-08".into(),
    };
    let id = book
        .save("", draft, Some("example-value-only-948"))
        .unwrap();
    assert_eq!(
        book.runtime("gemini").unwrap().chat.model(),
        "deepseek-sample"
    );
    assert!(stale.activate(&cards[0].id, UseFor::Chat).is_err());
    assert!(book.activate(&id, UseFor::Camera).is_err());
    book.activate(&id, UseFor::Chat).unwrap();
    let reopened = Book::open(&l.0).unwrap();
    assert_eq!(reopened.runtime("gemini").unwrap().chat.model(), "unit-08");
    assert!(reopened.runtime("deepseek").is_err());
    assert_eq!(
        reopened.secret(&id).unwrap().expose(),
        "example-value-only-948"
    );
    assert_eq!(reopened.revision(), book.revision());
    assert!(book.remove_edit(&id).is_err());
    assert_eq!(old, fs::read(&files).unwrap());
    let encrypted = fs::read(&book.path).unwrap();
    for secret in [
        "example-value-only-948",
        "fake-dark-blue-823",
        "fake-light-green-813",
        "unit-08",
    ] {
        assert!(
            !encrypted
                .windows(secret.len())
                .any(|w| w == secret.as_bytes())
        );
    }
    let mut bad = encrypted;
    let i = bad.len() / 2;
    bad[i] ^= 1;
    fs::write(&book.path, &bad).unwrap();
    assert!(Book::open(&l.0).is_err());
    assert_eq!(fs::read(&book.path).unwrap(), bad);
}
#[cfg(windows)]
#[test]
fn compact_api_changed_address_never_reuses_inherited_key() {
    let l = Lab::create();
    let mut book = Book::open(&l.0).unwrap();
    let card = &book.cards()[0];
    let mut draft = card.fields.clone();
    draft.url = "https://second.example.invalid/v1".into();
    assert!(book.probe(&card.id, &draft, None).is_err());
    assert!(book.save(&card.id, draft.clone(), None).is_err());
    draft.url = "https://api.deepseek.com/chat/completions".into();
    draft.model = "deepseek-preview".into();
    book.save(&card.id, draft, None).unwrap();
    assert!(book.saved(&card.id).unwrap().key.is_none());
    assert_eq!(
        book.secret(&card.id).unwrap().expose(),
        "fake-dark-blue-823"
    );
    book.remove_edit(&card.id).unwrap();
    assert_eq!(book.runtime("off").unwrap().chat.model(), "deepseek-sample");
    for malformed in [
        "http://external.invalid/v1",
        "https://user@external.invalid",
        "https://example.invalid/api?k=fake",
        "https://example.invalid/x#k",
        "file:///C:/",
        "http://127.0.0.1.example.invalid:65000",
        "http://localhost\\evil",
    ] {
        assert!(origin(malformed).is_err());
    }
}
#[tokio::test]
async fn compact_api_check_uses_only_models_on_exact_service() {
    let lab = Lab::create();
    let book = Book::open(&lab.0).unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let field = Fields {
        name: "临时".into(),
        url: format!(
            "http://{}/v1/chat/completions",
            listener.local_addr().unwrap()
        ),
        model: "a-local-one".into(),
    };
    let http = std::thread::spawn(move || {
        let (mut link, _) = listener.accept().unwrap();
        link.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
        let req = BufReader::new(&link)
            .lines()
            .map(Result::unwrap)
            .take_while(|v| !v.is_empty())
            .collect::<Vec<_>>();
        assert_eq!(req[0], "GET /v1/models HTTP/1.1");
        assert!(
            req.iter()
                .any(|r| r.eq_ignore_ascii_case("authorization: bearer temporary-green"))
        );
        let body = r#"{"data":[{"id":"a-local-one"}]}"#;
        write!(
            link,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )
        .unwrap();
    });
    let result = book
        .probe("", &field, Some("temporary-green"))
        .unwrap()
        .check()
        .await;
    assert!(result.is_ok());
    http.join().unwrap();
}
#[cfg(windows)]
#[test]
fn compact_api_reopens_local_install_without_original_directory() {
    let lab = Lab::create();
    let mut book = Book::open(&lab.0).unwrap();
    let id = book
        .save(
            "",
            Fields {
                name: "离线本机".into(),
                url: "http://127.0.0.1:8851/v1".into(),
                model: "offline/test".into(),
            },
            None,
        )
        .unwrap();
    book.activate(&id, UseFor::Chat).unwrap();
    fs::rename(lab.0.join("source"), lab.0.join("hidden")).unwrap();
    let b = Book::open(&lab.0).unwrap();
    assert!(b.runtime("gemini").is_err());
    assert_eq!(b.runtime("off").unwrap().chat.model(), "offline/test");
}
