//! The native wardrobe sends a local player event. Its Crazy choice
//! must match the ephemeral .ask file, and is consumed by Unity exactly once.
use super::{Peer, Session, wire};
use crate::{
    character::CharacterId,
    game_context::GameRuntimeContext,
    generation::cappie::fitting::{self, Fitting},
};
use serde_json::Value;
use std::{
    path::Path,
    sync::{Mutex, Weak},
    time::{Duration, SystemTime},
};
use tokio::sync::OnceCell;
use uuid::Uuid;

pub(in crate::game_link::unity) struct Pick {
    id: String,
    key: String,
    linked: Weak<Mutex<Session>>,
    pub(in crate::game_link::unity) decision: Option<Fitting>,
    done: OnceCell<Option<&'static str>>,
}
fn fresh(root: &Path, id: &str, key: &str) -> bool {
    let filename = format!("MitaCloset/{id}.ask");
    wire::checked(root, &filename)
        .ok()
        .and_then(|p| p.metadata().ok()?.modified().ok())
        .is_some_and(|mtime| {
            SystemTime::now().duration_since(mtime).map_or_else(
                |e| e.duration() <= Duration::from_secs(2),
                |d| d < Duration::from_secs(90),
            )
        })
        && wire::read(root, &filename).as_deref() == Some(format!("Crazy|{key}").as_str())
}
impl Peer {
    pub(in crate::game_link::unity) fn closet(
        &mut self,
        req: &Value,
        pick: &mut Option<Pick>,
    ) -> Option<GameRuntimeContext> {
        if req["type"] != "system_info_flush" {
            return None;
        }
        let data = &req["data"];
        let message = ["message", "reason_content", "reason"]
            .into_iter()
            .find_map(|s| data[s].as_str().filter(|m| m.starts_with("[MitaCloset:")))?;
        let (fields, _) = message.strip_prefix("[MitaCloset:")?.split_once("] ")?;
        let mut parts = fields.split(':');
        let (id, owner, mode, key) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        let actor = super::super::actor_of(req)?;
        if owner != actor.wire()
            || !fitting::supports(actor, key)
            || parts.next().is_some()
            || !wire::guid(id)
            || !fitting::valid(key)
            || key.len() > 160
        {
            return None;
        }
        let link = self.link.as_ref()?;
        let mut ctx = GameRuntimeContext::default();
        ctx.native.actor = Some(actor);
        let guid = Uuid::parse_str(id).ok()?;
        match (actor, mode) {
            (CharacterId::Crazy, "ask") => {
                let session = link.lock().ok()?;
                if !fresh(&session.transfer.root, id, key)
                    || wire::read(&session.transfer.root, &format!("MitaCloset/{id}.reply"))
                        .is_some()
                {
                    return None;
                }
                let decision = Fitting::new(key);
                if decision.is_none()
                    || crate::generation::cappie::restricted(&req["context"])
                    || crate::generation::cappie::outing::active(&req["context"])
                {
                    ctx.native.action_brief = Some("本次挑衣条件不满足，保留原来的衣服。".into());
                } else {
                    ctx.native.fitting = decision.clone();
                }
                *pick = Some(Pick {
                    id: id.to_owned(),
                    key: key.to_owned(),
                    linked: std::sync::Arc::downgrade(link),
                    decision,
                    done: OnceCell::new(),
                });
            }
            (CharacterId::Crazy, _) => return None,
            (_, "done") => {
                ctx.native.action_brief = Some(format!(
                    "衣柜已经确认换上玩家挑的「{}」，说出你自己的感受。",
                    crate::generation::cappie::outfit_title(actor, key)
                ));
            }
            (_, "failed") => {
                ctx.native.action_brief = Some("衣柜确认这次没换成功，仍然是之前的衣服。".into());
            }
            _ => return None,
        }
        if !self.first_click(super::Channel::Closet, guid) {
            *pick = None;
            return None;
        }
        Some(ctx)
    }
}
impl Pick {
    async fn exchange(&self) -> Option<&'static str> {
        let expired = Some("expired");
        let Some(link) = self.linked.upgrade() else {
            return expired;
        };
        let Ok(root) = link.lock().map(|s| s.transfer.root.clone()) else {
            return expired;
        };
        drop(link);
        let wear = self.decision.as_ref().is_some_and(Fitting::accepted);
        let reply = format!("MitaCloset/{}.reply", self.id);
        let ack = format!("MitaCloset/{}.ack", self.id);
        let Ok(dest) = wire::checked(&root, &reply) else {
            return expired;
        };
        if !fresh(&root, &self.id, &self.key) || dest.exists() || wire::read(&root, &ack).is_some()
        {
            return expired;
        }
        let value = format!("{}|Crazy|{}", if wear { "wear" } else { "keep" }, self.key);
        let tmp = dest.with_file_name(format!(".fit-{}.tmp", Uuid::new_v4().simple()));
        let Ok(mut f) = std::fs::File::create_new(&tmp) else {
            return expired;
        };
        use std::io::Write;
        let wrote = f
            .write_all(value.as_bytes())
            .and_then(|_| f.sync_all())
            .is_ok();
        drop(f);
        if !wrote
            || !fresh(&root, &self.id, &self.key)
            || crate::adapters::exclusive::publish_new(&tmp, &dest).is_err()
        {
            let _ = std::fs::remove_file(tmp);
            return expired;
        }
        if !wear {
            return None;
        }
        let begin = tokio::time::Instant::now();
        while begin.elapsed() < Duration::from_secs(4) && self.linked.strong_count() > 0 {
            match wire::read(&root, &ack).as_deref() {
                Some("ok") => return None,
                Some("failed") => return Some("declined_by_game"),
                _ => tokio::time::sleep(Duration::from_millis(45)).await,
            }
        }
        if wire::read(&root, &reply).as_deref() == Some(&value) {
            let _ = std::fs::remove_file(&dest);
        }
        Some("ack_timeout")
    }
    pub(in crate::game_link::unity) async fn result(&self) -> Option<&'static str> {
        *self.done.get_or_init(|| self.exchange()).await
    }
}
