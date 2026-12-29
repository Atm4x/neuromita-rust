//! Local game camera transport shared by the panel and explicit look requests.
//! Header offsets and the mapping name are specific to the F Native player.
use crate::{
    character::CharacterId,
    panel::model::{actor_code, epoch_ms},
};
use std::{
    ptr::null_mut,
    sync::atomic::{AtomicU32, AtomicU64, Ordering, fence},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
    System::Memory::{
        CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
        PAGE_READWRITE, UnmapViewOfFile,
    },
};

const CHANNEL: &str = r"Local\RustUnityTest.MitaVision.Preview.1";
const LIMIT: usize = 8 * 1024 * 1024;
const HEADER: usize = 64;
const MAGIC: u32 = 0x31564D4E;

pub struct Capture {
    pub data: Vec<u8>,
    pub stamp: u64,
    pub request: u32,
    pub actor: CharacterId,
    pub epoch: u32,
}

pub struct Preview {
    handle: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    panel: bool,
    pub last: u32,
    since: u64,
    key: Option<(CharacterId, u32)>,
}

impl Preview {
    pub fn open(now: u64) -> Result<Self, &'static str> {
        Self::open_named(CHANNEL, now)
    }
    fn open_named(name: &str, now: u64) -> Result<Self, &'static str> {
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: NUL-terminated name lives through the call. INVALID_HANDLE_VALUE
        // creates a pagefile-backed local mapping. No pointers leave this owner.
        let handle = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                null_mut(),
                PAGE_READWRITE,
                0,
                (LIMIT + HEADER) as u32,
                name.as_ptr(),
            )
        };
        if handle.is_null() {
            return Err("无法打开游戏的本地预览通道。");
        }
        // SAFETY: use the entire fixed-size view or fail. The handle and view
        // are retained until Drop. This object stays on the UI thread.
        let view = unsafe { MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, HEADER + LIMIT) };
        if view.Value.is_null() {
            // SAFETY: the handle is owned and no view was created.
            unsafe { CloseHandle(handle) };
            return Err("无法读取游戏预览区。");
        }
        let mut s = Self {
            handle,
            view,
            panel: true,
            last: 0,
            since: now,
            key: None,
        };
        s.last = s.word(16).load(Ordering::Acquire);
        s.ping(now);
        Ok(s)
    }
    fn word(&self, offset: usize) -> &AtomicU32 {
        assert!(offset <= HEADER - 4 && offset.is_multiple_of(4));
        // SAFETY: page-aligned view and aligned header field, checked above.
        unsafe { AtomicU32::from_ptr(self.view.Value.cast::<u8>().add(offset).cast()) }
    }
    fn long(&self, offset: usize) -> &AtomicU64 {
        assert!(offset <= HEADER - 8 && offset.is_multiple_of(8));
        // SAFETY: the 64-bit timestamp has an aligned slot in the same view.
        unsafe { AtomicU64::from_ptr(self.view.Value.cast::<u8>().add(offset).cast()) }
    }
    fn ping(&self, now: u64) {
        self.long(8).store(now, Ordering::Release);
        self.word(0).store(MAGIC, Ordering::Release);
    }
    pub fn request(&mut self) -> u32 {
        let counter = self.word(4);
        loop {
            let old = counter.load(Ordering::Acquire);
            let next = (old.wrapping_add(1) & 0x7fff_ffff).max(1);
            if counter
                .compare_exchange(old, next, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return next;
            }
        }
    }
    pub fn live(&mut self, now: u64) -> Option<(CharacterId, u32)> {
        self.ping(now);
        let heartbeat = self.long(48).load(Ordering::Acquire);
        let valid =
            heartbeat >= self.since && now.checked_sub(heartbeat).is_some_and(|age| age < 2200);
        self.key = if valid {
            actor_code(self.word(40).load(Ordering::Acquire) as i32)
                .map(|a| (a, self.word(44).load(Ordering::Acquire)))
        } else {
            None
        };
        self.key
    }
    pub fn read(&mut self, now: u64) -> Option<Capture> {
        let (actor, epoch) = self.key?;
        let seq = self.word(16).load(Ordering::Acquire);
        if seq == 0 || seq == self.last || seq & 1 != 0 {
            return None;
        }
        let size = self.word(32).load(Ordering::Acquire) as usize;
        let request = self.word(36).load(Ordering::Acquire);
        let stamp = self.long(24).load(Ordering::Acquire);
        if actor_code(self.word(20).load(Ordering::Acquire) as i32) != Some(actor)
            || stamp < self.since
            || now.checked_sub(stamp)? > 5000
            || !(24..=LIMIT).contains(&size)
        {
            return None;
        }
        let mut data = vec![0u8; size];
        // SAFETY: the non-overlapping destination owns size bytes, and the
        // fixed view extends HEADER+LIMIT bytes. Treat this as an advisory
        // snapshot only. Verify the writer's sequence again before decoding.
        unsafe {
            std::ptr::copy_nonoverlapping(
                self.view.Value.cast::<u8>().add(HEADER),
                data.as_mut_ptr(),
                size,
            )
        };
        fence(Ordering::SeqCst);
        if self.word(16).load(Ordering::Acquire) != seq
            || self.word(44).load(Ordering::Acquire) != epoch
            || actor_code(self.word(40).load(Ordering::Acquire) as i32) != Some(actor)
        {
            return None;
        }
        self.last = seq;
        Some(Capture {
            data,
            stamp,
            request,
            actor,
            epoch,
        })
    }
}
impl Drop for Preview {
    fn drop(&mut self) {
        if self.panel {
            self.word(0).store(0, Ordering::Release);
            self.long(8).store(0, Ordering::Release);
        }
        // SAFETY: the mapping and handle are owned and closed exactly once.
        unsafe {
            UnmapViewOfFile(self.view);
            CloseHandle(self.handle);
        }
    }
}

/// Only fresh captures from a single actor and camera generation.
pub(crate) fn capture_series(actor: CharacterId, count: usize) -> Option<Vec<Vec<u8>>> {
    let mut view = Preview::open(epoch_ms()).ok()?;
    view.panel = false;
    read_series(
        &mut view,
        actor,
        count,
        std::time::Duration::from_millis(2600),
    )
}

fn read_series(
    view: &mut Preview,
    actor: CharacterId,
    count: usize,
    timeout: std::time::Duration,
) -> Option<Vec<Vec<u8>>> {
    if !(1..=3).contains(&count) {
        return None;
    }
    let start = std::time::Instant::now();
    let mut epoch = None;
    let mut issued: Option<(u32, u64)> = None;
    let mut frames = Vec::with_capacity(count);
    let mut next = start;
    while start.elapsed() < timeout {
        let now = epoch_ms();
        if let Some((who, generation)) = view.live(now) {
            if who != actor || *epoch.get_or_insert(generation) != generation {
                return None;
            }
            if let Some((id, at)) = issued
                && let Some(frame) = view.read(now)
                && frame.request == id
                && frame.stamp >= at
            {
                if frame.data.len() > 2 * 1024 * 1024 {
                    return None;
                }
                frames.push(frame.data);
                if frames.len() == count {
                    return Some(frames);
                }
                issued = None;
                next = std::time::Instant::now() + std::time::Duration::from_millis(320);
            }
            // A simultaneous panel capture owns its request until Unity has
            // acknowledged it. Do not displace a pending manual photograph.
            let command = view.word(4).load(Ordering::Acquire);
            if std::time::Instant::now() >= next
                && issued.is_none_or(|(id, _)| command != id)
                && (command == view.word(36).load(Ordering::Acquire)
                    || (frames.is_empty()
                        && issued.is_none()
                        && start.elapsed().as_millis() > 1200))
            {
                issued = Some((view.request(), now));
            }
        } else if epoch.is_some() {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn motion_frames_share_one_epoch_and_follow_request_order() {
        use std::{thread, time::Duration};
        for change in [false, true] {
            let name = format!(r"Local\Motion.Test.{}", uuid::Uuid::new_v4());
            let mut view = Preview::open_named(&name, epoch_ms()).unwrap();
            let writer = thread::spawn(move || {
                let mut game = Preview::open_named(&name, epoch_ms()).unwrap();
                game.panel = false;
                game.word(40).store(1, Ordering::Release);
                game.word(44).store(17, Ordering::Release);
                game.long(48).store(epoch_ms(), Ordering::Release);
                let mut last = 0;
                for _ in 0..260 {
                    let id = game.word(4).load(Ordering::Acquire);
                    if id != last {
                        assert_eq!(id, last + 1);
                        game.word(16).store(id * 2 - 1, Ordering::Release);
                        game.word(20).store(1, Ordering::Release);
                        game.long(24).store(epoch_ms(), Ordering::Release);
                        game.word(32).store(50 + id, Ordering::Release);
                        game.word(36).store(id, Ordering::Release);
                        game.word(16).store(id * 2, Ordering::Release);
                        if id == 3 {
                            return;
                        }
                        if change {
                            thread::sleep(Duration::from_millis(100));
                            game.word(44).store(18, Ordering::Release);
                            return;
                        }
                        last = id;
                    }
                    thread::sleep(Duration::from_millis(8));
                }
                panic!("Missing camera request");
            });
            let got = read_series(&mut view, CharacterId::Cappie, 3, Duration::from_secs(2));
            writer.join().unwrap();
            if change {
                assert!(got.is_none());
            } else {
                assert_eq!(
                    got.unwrap().iter().map(Vec::len).collect::<Vec<_>>(),
                    [51, 52, 53]
                );
            }
        }
    }

    #[test]
    fn lens_one_shot_waits_for_own_frame_and_leaves_panel_live() {
        use std::{thread, time::Duration};
        let name = format!(r"Local\Preview.Test.{}", uuid::Uuid::new_v4());
        let panel = Preview::open_named(&name, epoch_ms()).unwrap();
        let mut view = Preview::open_named(&name, epoch_ms()).unwrap();
        view.panel = false;
        panel.word(40).store(1, Ordering::Release);
        panel.word(44).store(7, Ordering::Release);
        panel.long(48).store(epoch_ms(), Ordering::Release);
        assert!(read_series(&mut view, CharacterId::Kind, 1, Duration::from_millis(100)).is_none());
        assert_eq!(panel.word(4).load(Ordering::Acquire), 0);
        let writer = thread::spawn(move || {
            let mut game = Preview::open_named(&name, epoch_ms()).unwrap();
            game.panel = false;
            for _ in 0..80 {
                let id = game.word(4).load(Ordering::Acquire);
                if id > 0 {
                    for (seq, ack, len) in [(2, id + 1, 80), (4, id, 120)] {
                        game.word(16).store(seq - 1, Ordering::Release);
                        game.word(20).store(1, Ordering::Release);
                        game.long(24).store(epoch_ms(), Ordering::Release);
                        game.word(32).store(len, Ordering::Release);
                        game.word(36).store(ack, Ordering::Release);
                        game.word(16).store(seq, Ordering::Release);
                        thread::sleep(Duration::from_millis(45));
                    }
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
            panic!("game never received the request");
        });
        let capture =
            read_series(&mut view, CharacterId::Cappie, 1, Duration::from_secs(1)).unwrap();
        assert_eq!(capture[0].len(), 120);
        writer.join().unwrap();
        drop(view);
        assert_eq!(panel.word(0).load(Ordering::Acquire), MAGIC);
    }

    #[test]
    fn preview_protocol_checks_epoch_writer_and_disconnect() {
        let name = format!(r"Local\Cappie.Test.{}", uuid::Uuid::new_v4());
        let mut view = Preview::open_named(&name, 20_000).unwrap();
        assert_eq!(view.word(0).load(Ordering::Acquire), 827739470);
        assert!(view.live(20_010).is_none());
        view.word(40).store(1, Ordering::Release);
        view.word(44).store(7, Ordering::Release);
        view.long(48).store(20_100, Ordering::Release);
        assert_eq!(view.live(20_101), Some((CharacterId::Cappie, 7)));
        let click = view.request();
        view.word(16).store(1, Ordering::Release);
        view.word(20).store(1, Ordering::Release);
        view.long(24).store(20_100, Ordering::Release);
        view.word(32).store(200, Ordering::Release);
        view.word(36).store(click, Ordering::Release);
        assert!(view.read(20_120).is_none());
        view.word(16).store(2, Ordering::Release);
        let capture = view.read(20_200).unwrap();
        assert_eq!(
            (
                capture.data.len(),
                capture.actor,
                capture.request,
                capture.epoch
            ),
            (200, CharacterId::Cappie, click, 7)
        );
        assert!(view.read(20_201).is_none());
        view.word(16).store(4, Ordering::Release);
        view.word(32).store((LIMIT + 1) as u32, Ordering::Release);
        assert!(view.read(20_202).is_none());
        assert!(view.live(22_500).is_none());
    }
}

#[cfg(test)]
#[test]
fn roster_shared_memory_rejects_prior_actors_after_gyaru_takes_camera() {
    let name = format!(r"Local\Roster.Test.{}", uuid::Uuid::new_v4());
    let mut view = Preview::open_named(&name, 80_000).unwrap();
    view.word(40).store(11, Ordering::Release);
    view.word(44).store(18, Ordering::Release);
    view.long(48).store(80_012, Ordering::Release);
    assert_eq!(view.live(80_013), Some((CharacterId::Gyaru, 18)));
    view.word(20).store(2, Ordering::Release);
    view.word(16).store(76, Ordering::Release);
    view.long(24).store(80_012, Ordering::Release);
    view.word(32).store(72, Ordering::Release);
    assert!(view.read(80_035).is_none());
    view.word(20).store(11, Ordering::Release);
    view.word(16).store(78, Ordering::Release);
    let current = view.read(80_050).unwrap();
    assert_eq!((current.actor, current.epoch), (CharacterId::Gyaru, 18));
    view.word(40).store(9, Ordering::Release);
    assert!(view.live(80_111).is_none());
}
