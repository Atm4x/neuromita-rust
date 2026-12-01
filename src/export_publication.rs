//! Shared atomic no-clobber publication of explicitly selected export files.
use std::io::{self, Write};

#[derive(Debug)]
pub enum ExportPublication {
    Durable,
    PublishedDurabilityUnconfirmed(String),
}

pub fn publish(
    path: &std::path::Path,
    bytes: &[u8],
    max_bytes: usize,
) -> io::Result<ExportPublication> {
    publish_with_preflight(path, bytes, max_bytes, || Ok(()))
}

/// Publishes only fully written and synced bytes, never replacing an existing path.
/// Hard-link publication is intentionally required; unsupported filesystems fail closed.
pub fn publish_with_preflight(
    path: &std::path::Path,
    bytes: &[u8],
    max_bytes: usize,
    before_publish: impl FnOnce() -> io::Result<()>,
) -> io::Result<ExportPublication> {
    if bytes.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "archive export exceeds bounded byte limit",
        ));
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let _ = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "export requires a filename"))?;
    let mut pending = None;
    for _ in 0..8 {
        let temp = parent.join(format!(
            ".neuromita-export-{}.pending",
            uuid::Uuid::new_v4()
        ));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&temp) {
            Ok(file) => {
                pending = Some((temp, file));
                break;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    let (temp, mut file) = pending.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            "cannot allocate private export staging file",
        )
    })?;
    let prepublish = file
        .write_all(bytes)
        .and_then(|_| file.sync_all())
        .and_then(|_| before_publish());
    drop(file);
    let publication = prepublish.and_then(|_| std::fs::hard_link(&temp, path));
    if let Err(error) = publication {
        return match std::fs::remove_file(&temp) {
            Ok(()) => Err(error),
            Err(cleanup) => Err(io::Error::other(format!(
                "export not published ({error}); private staging cleanup failed at {}: {cleanup}",
                temp.display()
            ))),
        };
    }
    let mut warnings = Vec::new();
    if let Err(error) = std::fs::remove_file(&temp) {
        warnings.push(format!(
            "private staging cleanup failed at {}: {error}",
            temp.display()
        ));
    }
    if let Err(error) = std::fs::File::open(parent).and_then(|directory| directory.sync_all()) {
        warnings.push(format!("directory sync unavailable: {error}"));
    }
    if warnings.is_empty() {
        Ok(ExportPublication::Durable)
    } else {
        Ok(ExportPublication::PublishedDurabilityUnconfirmed(
            warnings.join("; "),
        ))
    }
}
