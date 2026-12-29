//! File protocol used by Native20 HomeChat. The player writes <guid>.in
//! atomically. Neither the location, recipient nor reply path comes from a
//! provider response. Keep the PC and Pocket epochs distinct across restarts.
use super::{CharacterId, Duration, Instant, RemoteDevice, Uuid, io};
use crate::{adapters::exclusive::publish_new, game_link::redirected};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

#[cfg(test)]
mod tests;

const MAX_INPUT: u64 = 8192;
const PULSE: Duration = Duration::from_secs(2);
const FRESH: Duration = Duration::from_secs(15);
const RETAIN: Duration = Duration::from_secs(600);

pub(super) struct Letter {
    pub id: Uuid,
    pub actor: CharacterId,
    pub recipient: &'static str,
    pub device: RemoteDevice,
    pub body: String,
}

fn parse(id: Uuid, contents: &str, epoch: &str, pocket: bool) -> Option<Letter> {
    let (session, text) = contents
        .strip_prefix('\u{feff}')
        .unwrap_or(contents)
        .split_once('\n')?;
    let (recipient, body) = text.split_once('\n')?;
    let body = body.trim();
    if session.trim_end_matches('\r') != epoch
        || body.is_empty()
        || body.encode_utf16().count() > 1000
        || body.contains('\0')
    {
        return None;
    }
    let recipient = recipient.trim_end_matches('\r');
    let (actor, recipient, device) = if pocket && recipient == "07" {
        (CharacterId::ShortHair, "07", RemoteDevice::Pocket07)
    } else {
        let actor = CharacterId::native(recipient).filter(|a| a.wire() == recipient)?;
        (
            actor,
            actor.wire(),
            if pocket {
                RemoteDevice::Pocket
            } else {
                RemoteDevice::HomePc
            },
        )
    };
    Some(Letter {
        id,
        actor,
        recipient,
        device,
        body: body.to_owned(),
    })
}

fn key(name: &str, ext: &str) -> Option<Uuid> {
    let stem = name.strip_suffix(ext)?;
    if stem.len() != 32
        || !stem
            .bytes()
            .all(|x| x.is_ascii_digit() || matches!(x, b'a'..=b'f'))
    {
        return None;
    }
    Uuid::parse_str(stem).ok().filter(|x| !x.is_nil())
}

fn regular(path: &Path) -> io::Result<fs::Metadata> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || redirected(&meta) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(meta)
}

fn read(path: &Path, max: u64) -> io::Result<String> {
    if regular(path)?.len() > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut text = String::new();
    fs::File::open(path)?
        .take(max + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(text)
}

pub(super) struct Mailbox {
    root: PathBuf,
    folder: PathBuf,
    pocket: bool,
    pub session: Uuid,
    epoch: String,
    pulse: Instant,
    seen: HashMap<Uuid, Instant>,
}

impl Mailbox {
    pub fn open(root: &Path, pocket: bool) -> io::Result<Self> {
        let mut folder = root.join("HomeChat");
        if pocket {
            folder.push("Pocket");
        }
        let session = Uuid::new_v4();
        let this = Self {
            root: root.into(),
            folder,
            pocket,
            session,
            epoch: session.simple().to_string(),
            pulse: Instant::now(),
            seen: HashMap::new(),
        };
        fs::create_dir_all(root)?;
        this.check_dirs(true)?;
        this.publish("server", &this.epoch, true)?;
        Ok(this)
    }

    fn check_dirs(&self, create: bool) -> io::Result<()> {
        for dir in std::iter::once(self.root.as_path())
            .chain(self.pocket.then(|| self.folder.parent()).flatten())
            .chain(std::iter::once(self.folder.as_path()))
        {
            if create
                && let Err(e) = fs::create_dir(dir)
                && e.kind() != io::ErrorKind::AlreadyExists
            {
                return Err(e);
            }
            let meta = fs::symlink_metadata(dir)?;
            if redirected(&meta) || !meta.is_dir() {
                return Err(io::ErrorKind::InvalidInput.into());
            }
        }
        Ok(())
    }

    fn publish(&self, name: &str, contents: &str, replace: bool) -> io::Result<()> {
        self.check_dirs(false)?;
        let dest = self.folder.join(name);
        match regular(&dest) {
            Ok(_) if !replace => return Err(io::ErrorKind::AlreadyExists.into()),
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let tmp = self
            .folder
            .join(format!(".rust-{}.tmp", Uuid::new_v4().simple()));
        let mut out = fs::File::create_new(&tmp)?;
        let result = out.write_all(contents.as_bytes());
        drop(out);
        let result = result.and_then(|_| {
            if replace {
                fs::rename(&tmp, &dest)
            } else {
                publish_new(&tmp, &dest)
            }
        });
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }

    fn owns_server(&self) -> bool {
        read(&self.folder.join("server"), 32).is_ok_and(|s| s == self.epoch)
    }

    pub fn finish(&self, letter: &Letter, reply: &str) -> io::Result<()> {
        self.check_dirs(false)?;
        if !self.owns_server() {
            return Err(io::ErrorKind::NotConnected.into());
        }
        let name = format!("{}.out", letter.id.simple());
        self.publish(
            &name,
            &format!("{}\n{}", letter.recipient, reply.trim()),
            false,
        )
    }

    fn consume(&mut self, path: &Path, id: Uuid) -> Option<Letter> {
        let meta = regular(path).ok()?;
        let fresh = meta.modified().ok().is_some_and(|when| {
            let now = SystemTime::now();
            now.duration_since(when)
                .or_else(|_| when.duration_since(now))
                .is_ok_and(|t| t <= FRESH)
        });
        let letter = if fresh
            && !self.seen.contains_key(&id)
            && matches!(fs::symlink_metadata(path.with_extension("out")), Err(e) if e.kind()==io::ErrorKind::NotFound)
        {
            read(path, MAX_INPUT)
                .ok()
                .and_then(|s| parse(id, &s, &self.epoch, self.pocket))
        } else {
            None
        };
        // Claim the request before starting any billable work. A closed player
        // may have withdrawn it while we were reading.
        fs::remove_file(path).ok()?;
        let letter = letter?;
        self.seen.insert(id, Instant::now());
        Some(letter)
    }

    pub fn poll(&mut self) -> io::Result<Vec<Letter>> {
        self.check_dirs(false)?;
        let pulse = self.pulse.elapsed() >= PULSE;
        if pulse {
            if !self.owns_server() && self.folder.join("server").try_exists()? {
                return Err(io::ErrorKind::NotConnected.into());
            }
            self.publish("server", &self.epoch, true)?;
            self.pulse = Instant::now();
            self.seen.retain(|_, t| t.elapsed() < RETAIN);
        } else if !self.owns_server() {
            return Ok(Vec::new());
        }
        let mut letters = Vec::new();
        let mut scanned = 0;
        for entry in fs::read_dir(&self.folder)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if let Some(id) = key(name, ".in") {
                if let Some(letter) = self.consume(&entry.path(), id) {
                    letters.push(letter);
                }
                scanned += 1;
                if scanned == 32 {
                    break;
                }
            } else if pulse
                && key(name, ".out").is_some()
                && regular(&entry.path())
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > RETAIN))
            {
                // The player may take 180 s to collect a response.
                let _ = fs::remove_file(entry.path());
            }
        }
        Ok(letters)
    }
}

impl Drop for Mailbox {
    fn drop(&mut self) {
        if self.check_dirs(false).is_ok() && self.owns_server() {
            let _ = fs::remove_file(self.folder.join("server"));
        }
    }
}
