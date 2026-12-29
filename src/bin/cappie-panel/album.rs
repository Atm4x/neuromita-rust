//! Optional local album. Only explicit user saves create files. Neither model
//! requests nor the backend can supply a pathname for reading or writing.
use super::{
    camera,
    present::notice,
    preview::Capture,
    view::{PhotoRow, Studio},
};
use neuromita::{character::CharacterId, panel::model::label};
use slint::{Image, ModelRc, VecModel};
use std::{
    fs,
    io::{Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
const MAX: u64 = 8 * 1024 * 1024;
const REPARSE: u32 = 0x400;
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const COUNT: usize = 100;

fn safe_dir(dir: &Path) -> bool {
    fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && m.file_attributes() & REPARSE == 0)
}
fn plain(m: &fs::Metadata) -> bool {
    m.is_file() && m.file_attributes() & REPARSE == 0 && (1..=MAX).contains(&m.len())
}
fn directory() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join("Photos"))
}
fn save_to(dir: &Path, frame: &Capture) -> Result<(), &'static str> {
    let suffix = match image::guess_format(&frame.data) {
        Ok(image::ImageFormat::Jpeg) => "jpg",
        Ok(image::ImageFormat::Png) => "png",
        _ => return Err("只支持保存游戏发来的 JPG 和 PNG 图片。"),
    };
    if !frame.actor.in_native_scene() || frame.stamp == 0 || frame.data.len() as u64 > MAX {
        return Err("图片或角色信息无效。");
    }
    if let Err(e) = fs::create_dir(dir)
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err("无法创建 Photos 文件夹。");
    }
    if !safe_dir(dir) {
        return Err("Photos 必须是本目录中的普通文件夹。");
    }
    let file = dir.join(format!("Mita-{}-{}.{suffix}", frame.stamp, frame.actor));
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(&file)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                "这张照片已经保存过了。"
            } else {
                "无法在 Photos 中创建照片。"
            }
        })?;
    if out
        .write_all(&frame.data)
        .and_then(|_| out.sync_all())
        .is_err()
    {
        drop(out);
        let _ = fs::remove_file(file);
        return Err("照片写入失败，请检查磁盘空间。");
    }
    Ok(())
}
pub fn save(frame: &Capture) -> Result<(), &'static str> {
    save_to(&directory().ok_or("面板路径无效。")?, frame)
}
struct Entry {
    path: PathBuf,
    who: CharacterId,
    stamp: u64,
    size: u64,
}
impl Entry {
    fn parse(path: PathBuf) -> Option<Self> {
        let name = path.file_name()?.to_str()?;
        let (stem, ext) = name.rsplit_once('.')?;
        if !matches!(ext, "png" | "jpg") {
            return None;
        }
        let (ms, actor) = stem.strip_prefix("Mita-")?.split_once('-')?;
        let who = CharacterId::parse(actor).filter(|who| who.in_native_scene())?;
        let stamp = ms
            .parse::<u64>()
            .ok()
            .filter(|n| *n > 0 && *n <= i64::MAX as u64 && ms == n.to_string())?;
        let meta = fs::symlink_metadata(&path).ok()?;
        if !plain(&meta) {
            return None;
        }
        Some(Self {
            path,
            who,
            stamp,
            size: meta.len(),
        })
    }
    fn bytes(&self) -> Option<Vec<u8>> {
        if !safe_dir(self.path.parent()?) {
            return None;
        }
        let f = fs::OpenOptions::new()
            .read(true)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(&self.path)
            .ok()?;
        let m = f.metadata().ok()?;
        if !plain(&m) || m.len() != self.size {
            return None;
        }
        let mut data = Vec::with_capacity(self.size as usize);
        f.take(MAX + 1).read_to_end(&mut data).ok()?;
        (data.len() as u64 == self.size).then_some(data)
    }
}
#[derive(Default)]
pub struct Album(Vec<Entry>);
impl Album {
    pub fn clear(&mut self, ui: &Studio) {
        self.0.clear();
        ui.set_photos(ModelRc::default());
        ui.set_gallery_loaded(false);
        ui.set_gallery_image(Image::default());
        ui.set_gallery_caption(Default::default());
        ui.set_gallery_position(0);
    }
    pub fn refresh(&mut self, ui: &Studio) {
        self.clear(ui);
        let Some(dir) = directory() else { return };
        if !dir.exists() {
            return;
        }
        if !safe_dir(&dir) {
            notice(ui, "Photos 文件夹不可用。", true);
            return;
        }
        let Ok(files) = fs::read_dir(&dir) else {
            notice(ui, "暂时无法读取相册。", true);
            return;
        };
        self.0 = files
            .flatten()
            .filter_map(|e| Entry::parse(e.path()))
            .collect();
        self.0
            .sort_unstable_by_key(|entry| std::cmp::Reverse(entry.stamp));
        self.0.truncate(COUNT);
        ui.set_photos(ModelRc::new(VecModel::from(
            self.0
                .iter()
                .map(|entry| PhotoRow {
                    name: label(entry.who).into(),
                    time: chrono::DateTime::from_timestamp_millis(entry.stamp as i64)
                        .map(|d| {
                            d.with_timezone(&chrono_tz::Asia::Shanghai)
                                .format("%Y-%m-%d   %H:%M:%S")
                                .to_string()
                        })
                        .unwrap_or_default()
                        .into(),
                    size: format!("{} KB", entry.size.div_ceil(1024)).into(),
                })
                .collect::<Vec<_>>(),
        )));
        self.show(ui, 0);
    }
    pub fn show(&self, ui: &Studio, index: i32) {
        let Some(entry) = self.0.get(index as usize) else {
            return;
        };
        ui.set_gallery_position(index);
        if let Some((picture, w, h)) = entry.bytes().and_then(|data| camera::decode(&data)) {
            ui.set_gallery_image(picture);
            ui.set_gallery_loaded(true);
            let name = entry.path.file_name().unwrap_or_default().to_string_lossy();
            ui.set_gallery_caption(format!("{w} × {h}    ·    {name}").into())
        } else {
            ui.set_gallery_image(Image::default());
            ui.set_gallery_loaded(false);
            ui.set_gallery_caption("照片已移动、损坏或大小发生变化，请刷新。".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roster_local_album_preserves_bytes_and_does_not_list_unowned_files() {
        let dir = std::env::temp_dir().join(format!("panel-photos-{}", uuid::Uuid::new_v4()));
        let frame = Capture {
            data: include_bytes!("../../../assets/launcher_ui/NM_Logo.png").to_vec(),
            stamp: 2066321721942,
            request: 37,
            epoch: 59,
            actor: CharacterId::Gyaru,
        };
        save_to(&dir, &frame).unwrap();
        let path = dir.join("Mita-2066321721942-Gyaru.png");
        let entry = Entry::parse(path.clone()).unwrap();
        assert_eq!(entry.who, CharacterId::Gyaru);
        assert_eq!(entry.bytes().unwrap(), frame.data);
        assert!(save_to(&dir, &frame).is_err());
        assert_eq!(fs::read(&path).unwrap(), frame.data);
        let other = dir.join("family.png");
        fs::write(&other, b"outside album").unwrap();
        assert!(Entry::parse(other.clone()).is_none());
        fs::remove_file(&other).unwrap();
        fs::remove_file(&path).unwrap();
        assert!(entry.bytes().is_none());
        fs::remove_dir(dir).unwrap();
    }
}
