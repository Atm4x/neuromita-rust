//! Gallery owns display-sized thumbnails, one original preview and its async directory scan.
use super::{file_work::FileWork, state::State};
use rune::{AppHandle, Image, ImageCache, ImageLimits, Waker};
use std::{path::{Path, PathBuf}, sync::Arc, time::SystemTime};

const PAGE_SIZE: usize = 16;
const THUMB_PT: f32 = 240.0;
const MAX_THUMB_SIDE: u32 = 512;
const SOURCE_SIDE: u32 = 8192;
const SOURCE_PIXELS: u64 = (SOURCE_SIDE as u64) * (SOURCE_SIDE as u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Photo {
    pub path: PathBuf,
    pub modified: SystemTime,
    pub bytes: u64,
}

impl Photo {
    pub fn key(&self) -> String {
        use std::fmt::Write;
        let mut key = String::from("gallery-photo-");
        for b in self.path.as_os_str().as_encoded_bytes() { write!(&mut key, "{b:02x}").unwrap(); }
        key
    }
}

fn scan(directory: &Path) -> Result<Vec<Photo>, String> {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    };
    let mut photos = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if !matches!(path.extension().and_then(|v| v.to_str()).map(str::to_ascii_lowercase).as_deref(), Some("png" | "jpg" | "jpeg" | "webp" | "bmp")) { continue; }
        if !entry.file_type().map_err(|e| e.to_string())?.is_file() { continue; }
        let metadata = match entry.metadata() {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.to_string()),
        };
        photos.push(Photo { path, modified: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH), bytes: metadata.len() });
    }
    photos.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| b.path.cmp(&a.path)));
    Ok(photos)
}

fn thumbnail_side(scale: f32) -> u32 {
    super::image_policy::physical_side(THUMB_PT, scale, MAX_THUMB_SIDE)
}

fn thumbnail_limits() -> ImageLimits {
    super::image_policy::static_limits(MAX_THUMB_SIDE, SOURCE_PIXELS)
}

pub(super) struct GalleryUi {
    pub directory: Option<PathBuf>,
    pub folder: super::resource_state::FolderWork,
    pub photos: Result<Vec<Photo>, String>,
    pub page: usize,
    pub newest_first: bool,
    pub thumbs: Vec<(usize, Image)>,
    pub selected: Option<(usize, Image)>,
    pub zoom: rune_kit::StageZoom,
    thumb_side: u32,
    ready_count: usize,
    waker: Waker,
    cache: ImageCache,
    work: Option<FileWork<Vec<Photo>>>,
}

impl Default for GalleryUi {
    fn default() -> Self {
        let waker: Waker = Arc::new(|| {});
        Self {
            directory: None, folder: Default::default(), photos: Ok(Vec::new()), page: 0, newest_first: true,
            thumbs: Vec::new(), selected: None, zoom: Default::default(),
            thumb_side: thumbnail_side(1.0), ready_count: 0,
            cache: ImageCache::new(waker.clone()), waker, work: None,
        }
    }
}

impl GalleryUi {
    pub fn bind(&mut self, directory: PathBuf, wake: Option<AppHandle<State>>) {
        if self.directory.as_ref() == Some(&directory) { return; }
        self.work = None;
        self.folder = Default::default();
        self.leave();
        self.photos = Ok(Vec::new());
        self.page = 0;
        self.directory = Some(directory);
        self.waker = Arc::new(move || { if let Some(handle) = &wake { handle.wake(); } });
        self.cache = ImageCache::new(self.waker.clone());
    }

    pub fn loading(&self) -> bool { self.work.is_some() }
    pub fn count(&self) -> usize { self.photos.as_ref().map_or(0, Vec::len) }
    pub fn pages(&self) -> usize { self.count().div_ceil(PAGE_SIZE).max(1) }
    pub fn photo(&self, index: usize) -> Option<&Photo> { self.photos.as_ref().ok()?.get(index) }

    fn ready_images(&self) -> usize {
        self.thumbs.iter().filter(|(_, image)| image.is_ready()).count()
            + usize::from(self.selected.as_ref().is_some_and(|(_, image)| image.is_ready()))
    }

    fn rebuild_thumbs(&mut self) {
        self.thumbs.clear();
        let start = self.page * PAGE_SIZE;
        let end = (start + PAGE_SIZE).min(self.count());
        for position in start..end {
            let index = if self.newest_first { position } else { self.count() - 1 - position };
            if let Some(photo) = self.photo(index) {
                let image = self.cache.file_scaled_with_limits(&photo.path, self.thumb_side as f32, 1.0, thumbnail_limits());
                self.thumbs.push((index, image));
            }
        }
        self.ready_count = self.ready_images();
    }

    pub fn set_scale(&mut self, scale: f32) -> bool {
        let side = thumbnail_side(scale);
        if self.thumb_side == side { return false; }
        self.thumb_side = side;
        if self.selected.is_some() { return false; }
        self.rebuild_thumbs();
        !self.thumbs.is_empty()
    }

    pub fn enter(&mut self) {
        if self.selected.is_none() && self.thumbs.is_empty() { self.rebuild_thumbs(); }
    }

    pub fn leave(&mut self) {
        self.selected = None;
        self.thumbs.clear();
        self.zoom = Default::default();
        self.ready_count = 0;
    }

    pub fn page_to(&mut self, page: usize) {
        self.page = page.min(self.pages() - 1);
        self.selected = None;
        self.zoom = Default::default();
        self.rebuild_thumbs();
    }

    pub fn close_photo(&mut self) {
        if self.selected.take().is_some() {
            self.zoom = Default::default();
            self.rebuild_thumbs();
        }
    }

    fn show_visible(&mut self, expected: &Photo) -> bool {
        let Some(index) = self.thumbs.iter().find_map(|(i, _)| (self.photo(*i) == Some(expected)).then_some(*i)) else { return false; };
        self.show(index);
        true
    }

    pub fn show(&mut self, index: usize) {
        if let Some(photo) = self.photo(index) {
            // Preserve the original-resolution viewer under Rune's native decode limits.
            let image = self.cache.file(&photo.path, THUMB_PT, 1.0);
            self.thumbs.clear();
            self.zoom = Default::default();
            self.selected = Some((index, image));
            self.ready_count = self.ready_images();
        }
    }

    pub fn step(&mut self, step: i32) {
        if let Some((index, _)) = &self.selected {
            let delta = if self.newest_first { step } else { -step };
            if let Some(next) = index.checked_add_signed(delta as isize).filter(|i| *i < self.count()) { self.show(next); }
        }
    }

    pub fn replace(&mut self, result: Result<Vec<Photo>, String>, active: bool) {
        self.leave();
        self.photos = result;
        self.page = self.page.min(self.pages() - 1);
        // Refresh must not reuse path-keyed decodes from a previous file revision,
        // even while a retiring Rune node temporarily keeps its old Pixels alive.
        self.cache = ImageCache::new(self.waker.clone());
        if active { self.rebuild_thumbs(); }
    }

    pub fn refresh(&mut self, wake: Option<AppHandle<State>>) -> bool {
        if self.work.is_some() { return false; }
        let Some(path) = self.directory.clone() else { return false; };
        match FileWork::spawn("neuromita-gallery-scan", wake, move || scan(&path)) {
            Ok(work) => self.work = Some(work),
            Err(error) => self.replace(Err(error), true),
        }
        true
    }

    pub fn poll(&mut self, active: bool) -> bool {
        let result = self.work.as_ref().and_then(FileWork::poll);
        let mut changed = false;
        if let Some(result) = result {
            self.work = None;
            self.replace(result, active);
            changed = true;
        }
        let ready = self.ready_images();
        changed |= self.ready_count != ready;
        self.ready_count = ready;
        active && changed
    }
}

impl State {
    pub(super) fn gallery_visible(&self, epoch: u64) -> bool {
        self.page == super::state::Page::Gallery && self.navigation_epoch() == epoch
            && !self.onboarding.requires_consent && !self.onboarding.requires_guide
    }

    pub(super) fn select_gallery_photo(&mut self, epoch: u64, expected: &Photo, tx: &mut rune::Tx) {
        if !self.gallery_visible(epoch) || !self.gallery_ui.show_visible(expected) { tx.live_only(); }
    }

    pub(super) fn open_gallery_photo(&mut self, epoch: u64, expected: &Photo, tx: &mut rune::Tx) {
        if !self.gallery_visible(epoch) || self.gallery_ui.selected.as_ref().and_then(|(i, _)| self.gallery_ui.photo(*i)) != Some(expected) {
            tx.live_only(); return;
        }
        if let Err(e) = tx.open_path(&expected.path) { self.error = Some(e.to_string()); }
        else { tx.live_only(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnail_policy_respects_device_scale_and_memory_ceiling() {
        assert_eq!(thumbnail_side(1.0), 240);
        assert_eq!(thumbnail_side(1.25), 300);
        assert_eq!(thumbnail_side(2.0), 480);
        assert_eq!(thumbnail_side(3.0), 512);
        assert_eq!(thumbnail_side(f32::NAN), 240);
        let limits = thumbnail_limits();
        assert_eq!(limits.max_side(), MAX_THUMB_SIDE);
        assert_eq!(limits.max_alloc(), 1024 * 1024);
        assert_eq!(limits.max_source_alloc(), 256 * 1024 * 1024);
        assert!(limits.first_frame_only());
    }

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("rune-gallery-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&root).unwrap();
            Self(root)
        }
    }
    impl Drop for TempDir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

    fn drain_scan(gallery: &mut GalleryUi, active: bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while gallery.loading() {
            let changed = gallery.poll(active);
            if !active { assert!(!changed, "hidden scan invalidated view"); }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    #[test]
    fn refresh_uses_new_pixels_even_if_retiring_handle_keeps_old_path_alive() {
        let root = TempDir::new();
        let other = TempDir::new();
        let path = root.0.join("a.png");
        rune::render::write_png(&path, 800, 400, &vec![255; 800 * 400 * 4]).unwrap();
        std::fs::write(other.0.join("only-new.jpg"), b"fixture").unwrap();
        let mut gallery = GalleryUi::default();
        gallery.bind(root.0.clone(), None);
        assert!(gallery.refresh(None));
        drain_scan(&mut gallery, true);
        let old = gallery.thumbs[0].1.clone();
        assert_eq!(old.wait().unwrap(), [240, 120]);
        rune::render::write_png(&path, 400, 800, &vec![255; 800 * 400 * 4]).unwrap();
        assert!(gallery.refresh(None));
        drain_scan(&mut gallery, true);
        let fresh = &gallery.thumbs[0].1;
        assert_eq!(fresh.wait().unwrap(), [120, 240]);
        assert_eq!(old.size(), Some([240, 120]));
        // Both workers can finish, but only the currently owned receiver can publish.
        assert!(gallery.refresh(None));
        gallery.bind(other.0.clone(), None);
        assert!(gallery.refresh(None));
        drain_scan(&mut gallery, false);
        assert!(gallery.thumbs.is_empty() && gallery.selected.is_none());
        assert_eq!(gallery.photo(0).unwrap().path, other.0.join("only-new.jpg"));
        assert_eq!(gallery.count(), 1);
    }

    #[test]
    fn decoded_thumbnail_page_has_a_constructive_mip_budget() {
        let root = TempDir::new();
        let path = root.0.join("first.png");
        rune::render::write_png(&path, 1024, 1024, &vec![255; 1024 * 1024 * 4]).unwrap();
        for i in 1..PAGE_SIZE { std::fs::copy(&path, root.0.join(format!("photo-{i}.png"))).unwrap(); }
        let mut gallery = GalleryUi::default();
        gallery.photos = scan(&root.0);
        gallery.page_to(0);
        let measure = |g: &GalleryUi, expected: u32| -> usize {
            assert_eq!(g.thumbs.len(), PAGE_SIZE);
            g.thumbs.iter().map(|(_, image)| {
                assert_eq!(image.wait().unwrap(), [expected, expected]);
                assert!(!image.is_animated());
                image.decoded_bytes()
            }).sum()
        };
        let one = measure(&gallery, 240);
        assert!(gallery.set_scale(1.25));
        let fractional = measure(&gallery, 300);
        assert!(gallery.set_scale(3.0));
        let capped = measure(&gallery, 512);
        let mip_pixels: usize = (0..=9).map(|level| (512usize >> level).pow(2)).sum();
        assert!(capped <= PAGE_SIZE * mip_pixels * 4);
        println!("gallery 16 images: 1x={one} bytes, 1.25x={fractional}, 3x capped={capped}, ceiling={}", PAGE_SIZE * mip_pixels * 4);
        gallery.show(0);
        assert!(gallery.thumbs.is_empty());
        let original = &gallery.selected.as_ref().unwrap().1;
        assert_eq!(original.wait().unwrap(), [1024, 1024]);
        println!("one original preview={} bytes", original.decoded_bytes());
        gallery.leave();
        assert!(gallery.selected.is_none() && gallery.thumbs.is_empty());
        gallery.enter();
        assert_eq!(gallery.thumbs.len(), PAGE_SIZE);
    }

    #[test]
    fn gallery_selection_uses_visible_identity_not_stale_position() {
        let root=TempDir::new();
        for name in ["a.png","b.png"] { rune::render::write_png(&root.0.join(name),8,8,&vec![127;8*8*4]).unwrap(); }
        let mut photos=scan(&root.0).unwrap();
        let old=photos[0].clone();
        let other=photos[1].clone();
        assert_ne!(old.key(),other.key());
        let mut state=State::fixture();state.navigate(super::super::state::Page::Gallery);
        let epoch=state.navigation_epoch();
        photos.swap(0,1);
        state.gallery_ui.replace(Ok(photos.clone()),true);
        state.select_gallery_photo(epoch,&old,&mut rune::Tx::default());
        assert_eq!(state.gallery_ui.selected.as_ref().unwrap().0,1);
        assert_eq!(state.gallery_ui.photo(1),Some(&old));
        state.gallery_ui.close_photo();
        photos[1].bytes+=1;
        state.gallery_ui.replace(Ok(photos),true);
        state.select_gallery_photo(epoch,&old,&mut rune::Tx::default());
        assert!(state.gallery_ui.selected.is_none());
        state.navigate(super::super::state::Page::Home);
        state.navigate(super::super::state::Page::Gallery);
        state.select_gallery_photo(epoch,&other,&mut rune::Tx::default());
        assert!(state.gallery_ui.selected.is_none());
        let epoch=state.navigation_epoch();
        let mut rt=rune::Runtime::new(state,super::super::view,(1120.,680.),rune::Env::new(true,1.));
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        rt.update(|_,tx|tx.focus(&other.key(),true));
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert_eq!(rt.presented_focus_key(),Some(other.key().as_str()));
        rt.key(rune::KeyEvent{key:rune::Key::Enter,mods:Default::default()});
        rt.frame(0.016);rt.settle_all();rt.frame(0.016);
        assert_eq!(rt.state.gallery_ui.selected.as_ref().unwrap().0,0);
        rt.update(|s,tx|s.open_gallery_photo(epoch,&old,tx));rt.frame(0.016);
        assert!(rt.take_path_requests().is_empty());
        rt.update(|s,tx|s.open_gallery_photo(epoch,&other,tx));rt.frame(0.016);
        assert_eq!(rt.take_path_requests(),vec![rune::PathRequest{path:other.path,action:rune::PathAction::Open}]);
    }

    #[test]
    fn scan_ignores_non_photos_and_directory_entries() {
        let root = std::env::temp_dir().join(format!("rune-gallery-scan-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("selfie.jpg"), b"fixture").unwrap();
        std::fs::write(root.join("not-photo.txt"), b"not an image").unwrap();
        std::fs::create_dir(root.join("folder.png")).unwrap();
        let photos = scan(&root).unwrap();
        assert_eq!(photos.len(), 1);
        assert_eq!(photos[0].path.file_name().unwrap(), "selfie.jpg");
        assert_eq!(photos[0].bytes, 7);
        std::fs::remove_dir_all(root).unwrap();
    }
}
