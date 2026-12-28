use std::{
    fs,
    path::{Path, PathBuf},
};

use neuromita::{
    character::CharacterId,
    timeline::{
        conversation::append_conversation_message,
        domain::{AppendGuard, BranchId, SessionId, TimelineMessagePart, TimelineStore},
        file_attachments::{LocalAttachmentError, compose_local_file_message, import_local_file},
        storage::assets::{TimelineAssetError, TimelineAssetStore},
        view::TimelineMessageQueries,
    },
};
use uuid::Uuid;

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("nm-file-chat-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

#[test]
fn local_file_creates_one_private_canonical_event_without_source_path() {
    let temp = TempDir::new();
    let path = temp.path().join("private-document.PNG");
    let png = include_bytes!("../../assets/avatars/crazy.png");
    fs::write(&path, png).unwrap();
    let assets = TimelineAssetStore::new(temp.path().join("assets"), 8 * 1024 * 1024).unwrap();
    let part = import_local_file(&assets, &path).unwrap();
    let reference = part.asset().unwrap().clone();
    assert!(matches!(part, TimelineMessagePart::Image { .. }));
    assert_eq!(reference.media_type, "image/png");
    let message = compose_local_file_message(CharacterId::Crazy, "look".into(), part).unwrap();
    let event = message.id;
    assert!(message.content.to_string().contains("look"));
    assert!(!message.content.to_string().contains("private-document"));
    assert!(
        !message
            .content
            .to_string()
            .contains(&temp.path().display().to_string())
    );
    let mut repo = TimelineStore::new();
    let branch = BranchId::new();
    repo.create_session(SessionId::new(), branch).unwrap();
    append_conversation_message(
        &mut repo,
        branch,
        0,
        AppendGuard {
            selection_generation: 1,
            context: None,
            accepted_reply_revision: None,
        },
        message,
    )
    .unwrap();
    let visible = TimelineMessageQueries::capture(&repo, branch, CharacterId::Crazy, None).unwrap();
    let hidden = TimelineMessageQueries::capture(&repo, branch, CharacterId::Kind, None).unwrap();
    assert_eq!(visible.count(), 1);
    assert_eq!(hidden.count(), 0);
    let fields = &visible.messages()[0].fields;
    assert_eq!(
        fields["provenance"],
        serde_json::json!({"source":"file","perspective":"player","representation":"frame","trigger":"explicit_send"})
    );
    assert_eq!(
        assets.read_visible(&visible, event, &reference).unwrap(),
        png
    );
    assert!(matches!(
        assets.read_visible(&hidden, event, &reference),
        Err(TimelineAssetError::NotVisible)
    ));
}

#[test]
fn failed_file_open_or_oversize_prevents_message_creation() {
    let temp = TempDir::new();
    let assets = TimelineAssetStore::new(temp.path().join("assets"), 4).unwrap();
    assert!(matches!(
        import_local_file(&assets, &temp.path().join("absent.png")),
        Err(LocalAttachmentError::Io(_))
    ));
    let path = temp.path().join("large.mp3");
    fs::write(&path, b"12345").unwrap();
    assert!(matches!(
        import_local_file(&assets, &path),
        Err(LocalAttachmentError::Asset(TimelineAssetError::TooLarge))
    ));
    let part = assets.import("image/png", b"a".as_slice()).unwrap();
    assert!(matches!(
        compose_local_file_message(
            CharacterId::Crazy,
            "a".repeat(65537),
            TimelineMessagePart::Image { asset: part }
        ),
        Err(LocalAttachmentError::TextTooLarge)
    ));
}

#[test]
fn generic_file_and_attachment_only_message_remain_structured() {
    let temp = TempDir::new();
    let assets = TimelineAssetStore::new(temp.path().join("assets"), 1024).unwrap();
    let path = temp.path().join("notes.pdf");
    fs::write(&path, b"a pdf fixture").unwrap();
    let part = import_local_file(&assets, &path).unwrap();
    assert!(matches!(part, TimelineMessagePart::File { .. }));
    let msg = compose_local_file_message(CharacterId::Kind, String::new(), part).unwrap();
    assert_eq!(msg.content.as_array().unwrap().len(), 1);
    assert_eq!(msg.content[0]["type"], "file");
    assert_eq!(msg.audience.seen_by.len(), 1);
    assert!(msg.audience.seen_by.contains(&CharacterId::Kind));
}

#[test]
fn visual_files_validate_content_and_size_before_asset_import() {
    let temp = TempDir::new();
    let root = temp.path().join("assets");
    let assets = TimelineAssetStore::new(&root, 32 * 1024 * 1024).unwrap();
    let path = temp.path().join("wrong.jpg");
    fs::write(&path, include_bytes!("../../assets/avatars/crazy.png")).unwrap();
    assert!(matches!(
        import_local_file(&assets, &path),
        Err(LocalAttachmentError::InvalidImage(_))
    ));
    fs::write(&path, [255, 216, 1, 2, 255, 217]).unwrap();
    assert!(matches!(
        import_local_file(&assets, &path),
        Err(LocalAttachmentError::InvalidImage(_))
    ));
    fs::write(&path, vec![0; 8 * 1024 * 1024 + 1]).unwrap();
    assert!(matches!(
        import_local_file(&assets, &path),
        Err(LocalAttachmentError::Asset(TimelineAssetError::TooLarge))
    ));
    let mut encoded = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(8193, 1)
        .write_to(&mut encoded, image::ImageFormat::Png)
        .unwrap();
    let path = temp.path().join("oversized.png");
    fs::write(&path, encoded.into_inner()).unwrap();
    assert!(matches!(
        import_local_file(&assets, &path),
        Err(LocalAttachmentError::InvalidImage(_))
    ));
    assert!(!root.join("objects").exists());
}

#[test]
fn supported_visual_formats_import_original_bytes_and_deduplicate() {
    let temp = TempDir::new();
    let assets = TimelineAssetStore::new(temp.path().join("assets"), 8 * 1024 * 1024).unwrap();
    for (extension, format) in [
        ("png", image::ImageFormat::Png),
        ("gif", image::ImageFormat::Gif),
        ("webp", image::ImageFormat::WebP),
    ] {
        let mut encoded = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(2, 2)
            .write_to(&mut encoded, format)
            .unwrap();
        let path = temp.path().join(format!("image.{extension}"));
        fs::write(&path, encoded.into_inner()).unwrap();
        let a = import_local_file(&assets, &path).unwrap();
        let b = import_local_file(&assets, &path).unwrap();
        assert_eq!(a.asset(), b.asset());
        assets.verify(a.asset().unwrap()).unwrap();
    }
    let path = temp.path().join("image.jpg");
    fs::write(&path, include_bytes!("../../assets/launcher_ui/bg.jpg")).unwrap();
    let a = import_local_file(&assets, &path).unwrap();
    assert_eq!(
        a.asset(),
        import_local_file(&assets, &path).unwrap().asset()
    );
}
