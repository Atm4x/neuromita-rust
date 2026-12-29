//! Native20 publishes a separate GUID after hello. Only the game creates
//! session, capstate, HH2 state, and consumption receipts. No path from the
//! network is ever opened. All records are single-line, bounded UTF-8.
use crate::character::CharacterId;
use crate::generation::cappie::social::Interaction::{self, *};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

const LIMIT: u64 = 200;
pub(super) const NOT_READY: &str = "游戏尚未确认互动连接。";
pub(super) const CHANGED: &str = "刚才的互动条件变了，这次没有发出邀请。";
pub(super) const STORAGE: &str = "游戏互动文件暂时不可用，这次没有发出邀请。";
pub(super) const HANDS: &str = "牵手需要双方空出手，靠近并在平地站稳，或在同侧相邻座位并排坐稳。";
pub(super) const REVOKING: &str = "上一次邀请正在撤回。";
pub(super) const IN_HAND: &str = "这次牵手已经在进行中，按 E 可以松手。";
pub(super) const CAP: &str = "未收到当前帽子状态。";

use crate::game_link::redirected;

pub(super) fn checked(root: &Path, name: &str) -> io::Result<PathBuf> {
    let path = root.join(name);
    for dir in [root, path.parent().unwrap()] {
        let info = fs::symlink_metadata(dir)?;
        if !info.is_dir() || redirected(&info) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
    }
    match fs::symlink_metadata(&path) {
        Ok(info) if !info.is_file() || redirected(&info) || info.len() > LIMIT => {
            Err(io::ErrorKind::InvalidData.into())
        }
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(path),
    }
}

// A Native frame can open a permit with FileShare.Read while Rust is
// withdrawing it. Retry the file operation only, never the model or action.
// Use a short bounded wait because we hold the session lock here.
fn retry_shared_file<T>(mut attempt: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut waits = [2, 4, 8, 16].into_iter();
    loop {
        match attempt() {
            Err(error) if cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 33)) => {
                let Some(ms) = waits.next() else {
                    return Err(error);
                };
                tracing::debug!(ms, code = ?error.raw_os_error(), "Native permit file busy");
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
            result => return result,
        }
    }
}

fn record(root: &Path, name: &str) -> io::Result<Option<String>> {
    let mut value = String::new();
    let file = match fs::File::open(checked(root, name)?) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let size = file.take(LIMIT + 1).read_to_string(&mut value)?;
    if size as u64 > LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(Some(value.trim_start_matches('\u{feff}').to_owned()))
}

pub(super) fn read(root: &Path, name: &str) -> Option<String> {
    retry_shared_file(|| record(root, name)).ok().flatten()
}

pub(super) fn guid(value: &str) -> bool {
    value.len() == 32
        && value.bytes().all(|b| b.is_ascii_hexdigit())
        && !value.bytes().all(|b| b == b'0')
}

pub(super) fn marker(root: &Path) -> Option<String> {
    read(root, "HeadPat/session").filter(|id| guid(id))
}

fn publish(root: &Path, session: &str, name: &str, contents: &str) -> io::Result<()> {
    let dest = checked(root, name)?;
    let previous = retry_shared_file(|| record(root, name))?;
    let tmp = dest.with_file_name(format!(".rust-{}.tmp", Uuid::new_v4().simple()));
    let mut out = fs::File::create_new(&tmp)?;
    let written = out.write_all(contents.as_bytes());
    drop(out);
    let result = written.and_then(|_| {
        retry_shared_file(|| {
            if record(root, "HeadPat/session")?.as_deref() != Some(session)
                || record(root, name)? != previous
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
            fs::rename(&tmp, &dest)
        })
    });
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Hands {
    pub ticket: String,
    pub mode: String,
}

pub(super) fn hands_for(root: &Path, session: &str, actor: CharacterId, now: u64) -> Option<Hands> {
    let state = read(root, "HandHold/state")?;
    let parts = state.split('|').collect::<Vec<_>>();
    let ["HH2", peer, ticket, target, mode, beat] = *parts.as_slice() else {
        return None;
    };
    // Native refreshes every two seconds. An old file left by another run
    // must never reopen an invitation, even when the names happen to match.
    let age = now.checked_sub(beat.parse().ok()?)?;
    (session == peer && target == actor.wire() && guid(ticket) && age <= 6).then(|| Hands {
        ticket: ticket.to_owned(),
        mode: mode.to_owned(),
    })
}

pub(super) fn cap(root: &Path, session: &str) -> Option<(Interaction, String)> {
    let state = read(root, "HeadPat/Cappie.capstate")?;
    let parts = state.split('|').collect::<Vec<_>>();
    let [peer, direction, id] = *parts.as_slice() else {
        return None;
    };
    if peer != session || !guid(id) {
        return None;
    }
    Some((
        match direction {
            "CapOn" => CapOn,
            "CapOff" => CapOff,
            _ => return None,
        },
        id.to_owned(),
    ))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Proof {
    pub actor: CharacterId,
    pub hand: Option<Hands>,
    pub cap: Option<String>,
}

impl Default for Proof {
    fn default() -> Self {
        Self {
            actor: CharacterId::Cappie,
            hand: None,
            cap: None,
        }
    }
}

pub(super) fn verify_for(
    root: &Path,
    session: &str,
    actor: CharacterId,
    kind: Interaction,
    now: u64,
) -> Result<Proof, &'static str> {
    if !actor.in_native_scene() || marker(root).as_deref() != Some(session) {
        return Err(NOT_READY);
    }
    let mut proof = Proof {
        actor,
        ..Default::default()
    };
    match kind {
        Hug | Gaze => {
            // Native consumes a shared, session-bound cancel file on its
            // next tick. Do not let a pending cancel kill a fresh invitation.
            if let Some(deny) = read(root, &format!("HeadPat/{}.hugdeny", actor.wire()))
                && let [peer, target, when] = *deny.split('|').collect::<Vec<_>>().as_slice()
                && peer == session
                && target == actor.wire()
                && when
                    .parse::<u64>()
                    .is_ok_and(|ts| now.checked_sub(ts).is_some_and(|age| age <= 5))
            {
                return Err(REVOKING);
            }
        }
        Hold => {
            let hand = hands_for(root, session, actor, now).ok_or(HANDS)?;
            if matches!(
                hand.mode.as_str(),
                "pending" | "holding_walk" | "holding_seat"
            ) {
                return Err(IN_HAND);
            }
            if !matches!(hand.mode.as_str(), "ready" | "walk") {
                return Err(HANDS);
            }
            proof.hand = Some(hand);
        }
        CapOn | CapOff => {
            if actor != CharacterId::Cappie {
                return Err(CAP);
            }
            let (direction, id) = cap(root, session).ok_or(CAP)?;
            if direction != kind {
                return Err(if kind == CapOn {
                    "帽子已经戴着啦。"
                } else {
                    "帽子已经摘掉啦。"
                });
            }
            proof.cap = Some(id);
        }
        _ => {}
    }
    Ok(proof)
}

// Names and action labels come from BatchE.InteractionPermits.Extension.
// A head pat carries an expression. All other actions carry the enum name.
fn touch(kind: Interaction) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match kind {
        Kiss => ("kiss", "Kiss", "kissdone"),
        Head => ("permit", "Smile", "done"),
        Face => ("FacePat", "FacePat", "FacePat.done"),
        Carry => ("Carry", "Carry", "Carry.done"),
        CapOff => ("CapOff", "CapOff", "CapOff.done"),
        CapOn => ("CapOn", "CapOn", "CapOn.done"),
        _ => return None,
    })
}

pub(super) fn touch_receipt(
    root: &Path,
    session: &str,
    actor: CharacterId,
    kind: Interaction,
    id: &str,
) -> bool {
    touch(kind).is_some_and(|(_, _, receipt)| {
        read(root, &format!("HeadPat/{}.{receipt}", actor.wire())).as_deref()
            == Some(format!("{session}|{id}").as_str())
    })
}

#[derive(Debug)]
pub(super) struct Offer {
    pub actor: CharacterId,
    pub kind: Interaction,
    pub id: String,
    pub expires: u64,
    pub consumed: bool,
    pub(super) evidence: Option<super::super::receipts::Action>,
    hand: Option<Hands>,
    file: Option<(String, String)>,
    issued: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Progress {
    Waiting,
    Taken,
    Holding,
    Completed,
    Released,
    Rejected,
    Cancelled,
    Lost,
}

impl Offer {
    pub fn create(
        root: &Path,
        session: &str,
        kind: Interaction,
        proof: &Proof,
        now: u64,
    ) -> Result<Self, &'static str> {
        let actor = proof.actor;
        if verify_for(root, session, actor, kind, now)? != *proof {
            return Err(CHANGED);
        }
        let id = Uuid::new_v4().simple().to_string();
        let expires = now
            + match kind {
                Hug | Gaze => 600,
                Hold => 90,
                CapOn | CapOff => 15,
                _ => 55,
            };
        let file = if let Some(hand) = &proof.hand {
            // SeatLink.Poll checks issued <= now and passes the issue time
            // directly to its 90-second PermitWindow. Only HeadPat and its
            // siblings use an expiration timestamp on the wire.
            Some((
                "HandHold/reply".into(),
                format!(
                    "HH2|{session}|{}|{}|offer|{id}|{now}",
                    hand.ticket,
                    actor.wire()
                ),
            ))
        } else {
            // Both actor and extension come from typed catalogs. No request
            // text is used to construct a file path.
            touch(kind).map(|(ext, action, _)| {
                (
                    format!("HeadPat/{}.{ext}", actor.wire()),
                    format!("{session}|allow|{expires}|{id}|{action}"),
                )
            })
        };
        if let Some((name, contents)) = &file {
            publish(root, session, name, contents).map_err(|e| {
                tracing::warn!(action = kind.label(), code = ?e.raw_os_error(), "Native invitation write failed");
                STORAGE
            })?;
        }
        Ok(Self {
            actor,
            kind,
            id,
            expires,
            consumed: false,
            evidence: None,
            hand: proof.hand.clone(),
            file,
            issued: now,
        })
    }

    pub(super) fn report(&self, phase: super::super::receipts::Phase) {
        if let Some(action) = &self.evidence {
            action.advance(phase);
        }
    }

    pub fn progress(&self, root: &Path, session: &str, now: u64) -> Progress {
        use Progress::*;
        if marker(root).as_deref() != Some(session) {
            return Lost;
        }
        if let Some(hand) = &self.hand {
            if let Some(receipt) = read(root, "HandHold/receipt") {
                let fields = receipt.split('|').collect::<Vec<_>>();
                if let ["HH2", peer, ticket, target, state, when, ms] = *fields.as_slice()
                    && target == self.actor.wire()
                    && session == peer
                    && ticket == hand.ticket
                    && ms.parse::<u64>().is_ok()
                    && when
                        .parse::<u64>()
                        .is_ok_and(|t| (self.issued..=now).contains(&t))
                {
                    return match state {
                        "completed" => Released,
                        "cancelled" => Cancelled,
                        "rejected" => Rejected,
                        _ => Lost,
                    };
                }
            }
            return match hands_for(root, session, self.actor, now) {
                Some(h)
                    if h.ticket == hand.ticket
                        && matches!(h.mode.as_str(), "holding_walk" | "holding_seat") =>
                {
                    Holding
                }
                Some(h) if h.ticket == hand.ticket && h.mode == "pending" => Taken,
                Some(h) if h == *hand && !self.consumed => Waiting,
                _ => Lost,
            };
        }
        if touch_receipt(root, session, self.actor, self.kind, &self.id) {
            // Carry re-reads the consumed permit until the player sets her
            // down. Its receipt confirms admission, not that playback ended.
            return if matches!(self.kind, Carry | Face) {
                Taken
            } else {
                Completed
            };
        }
        if let Some((name, contents)) = &self.file
            && read(root, name).as_deref() != Some(contents)
        {
            return Lost;
        }
        Waiting
    }

    pub fn withdraw(&self, root: &Path, session: &str, now: u64) -> io::Result<()> {
        if let Some((name, contents)) = &self.file {
            return retry_shared_file(|| {
                // A later frame may already have moved to a different
                // session or replaced the file while we waited.
                if record(root, "HeadPat/session")?.as_deref() != Some(session)
                    || record(root, name)?.as_ref() != Some(contents)
                {
                    return Ok(());
                }
                match fs::remove_file(checked(root, name)?) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                    result => result,
                }
            });
        } else if marker(root).as_deref() != Some(session) {
            return Ok(());
        } else if matches!(self.kind, Hug | Gaze) && now < self.expires {
            publish(
                root,
                session,
                &format!("HeadPat/{}.hugdeny", self.actor.wire()),
                &format!("{session}|{}|{now}", self.actor.wire()),
            )?;
        }
        Ok(())
    }
}
