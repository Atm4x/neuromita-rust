//! Cooperating file writers: one stable sidecar lock and atomic replacement.

use std::{io::Write, path::Path};

/// Explicitly releases the OS lock independently of inherited file handles.
pub(crate) struct FileWriterLease {
    file: std::fs::File,
}

impl Drop for FileWriterLease {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

pub(crate) fn writer_lock(path: &Path) -> Result<FileWriterLease, std::io::Error> {
    let name = path.file_name().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "path has no file name")
    })?;
    let mut lock_name = name.to_os_string();
    lock_name.push(".lock");
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_file_name(lock_name))?;
    file.lock()?;
    Ok(FileWriterLease { file })
}

pub(crate) fn atomic_replace(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    publish(path, bytes, true)
}

pub(crate) fn atomic_create(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    publish(path, bytes, false)
}

fn publish(path: &Path, bytes: &[u8], replace: bool) -> Result<(), std::io::Error> {
    let name = path.file_name().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "path has no file name")
    })?;
    let mut temporary = name.to_os_string();
    temporary.push(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let temporary = path.with_file_name(temporary);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        if replace {
            std::fs::rename(&temporary, path)
        } else {
            std::fs::hard_link(&temporary, path)
        }
    })();
    if !replace || result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    fn writer_unlocks_while_inherited_descriptor_is_still_open() {
        let root = std::env::temp_dir().join(format!("settings-lock-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("settings.json");
        let first = writer_lock(&path).unwrap();
        let inherited = first.file.try_clone().unwrap();
        drop(first);
        let second = writer_lock(&path).unwrap();
        drop(second);
        drop(inherited);
        std::fs::remove_dir_all(root).unwrap();
    }
}
