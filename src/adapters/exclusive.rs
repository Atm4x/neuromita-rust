//! Publish a fully written, synced file from the same directory. The target
//! must never be replaced. Callers own cleanup of the staging path on failure.
use std::{io, path::Path};

#[cfg(windows)]
pub(crate) fn publish_new(temp: &Path, dest: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};
    fn wide(path: &Path) -> io::Result<Vec<u16>> {
        let mut data: Vec<_> = path.as_os_str().encode_wide().collect();
        if data.contains(&0) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        data.push(0);
        Ok(data)
    }
    let a = wide(temp)?;
    let b = wide(dest)?;
    // SAFETY: buffers are alive and NUL-terminated. No COPY_ALLOWED or
    // REPLACE_EXISTING: the rename is on-volume and fails on conflicts.
    // A Windows folder may allow renames but forbid NTFS hard links.
    if unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
pub(crate) fn publish_new(temp: &Path, dest: &Path) -> io::Result<()> {
    std::fs::hard_link(temp, dest)?;
    let _ = std::fs::remove_file(temp);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::publish_new;
    use std::{
        fs, io,
        sync::{Arc, Barrier},
        thread,
    };
    use uuid::Uuid;

    #[test]
    fn studio_exclusive_publish_concurrent_chinese_path() {
        let parent = std::env::temp_dir().join(format!("面板 验证 {}", Uuid::new_v4()));
        fs::create_dir(&parent).unwrap();
        let dest = parent.join("已确认 输出.json");
        let barrier = Arc::new(Barrier::new(3));
        let pending = (0..3u8)
            .map(|number| {
                let out = dest.clone();
                let tmp = parent.join(format!("源 {number}.tmp"));
                let barrier = barrier.clone();
                thread::spawn(move || {
                    fs::write(&tmp, [number; 8192]).unwrap();
                    barrier.wait();
                    let result = publish_new(&tmp, &out);
                    match result {
                        Ok(()) => {
                            assert!(!tmp.exists());
                            Some(number)
                        }
                        Err(e) => {
                            assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
                            assert_eq!(fs::read(&tmp).unwrap(), [number; 8192]);
                            fs::remove_file(tmp).unwrap();
                            None
                        }
                    }
                })
            })
            .collect::<Vec<_>>();
        let won: Vec<_> = pending
            .into_iter()
            .filter_map(|t| t.join().unwrap())
            .collect();
        assert_eq!(won.len(), 1);
        assert_eq!(fs::read(&dest).unwrap(), [won[0]; 8192]);
        fs::remove_file(dest).unwrap();
        fs::remove_dir(parent).unwrap();
    }
}
