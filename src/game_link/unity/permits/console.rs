//! Native console buttons send a one-shot proposal on the existing game
//! connection. No player utterance, model call, voice line or timeline entry.
use super::{Interaction, Offer, Peer, Phase, Trail, Value, now, wire};
use crate::character::CharacterId;
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

const INVALID: &str = "这次控制台请求无效，请重新打开控制台。";
const WAIT: &str = "请等当前互动结束，再发出新的邀请。";

// A correction is tied to the actual published ticket, never a task id,
// command argument or a model-supplied coordinate. Both entry points use
// the same fit. The game still owns selection, reach, contact and receipt.
pub(in crate::game_link::unity) struct ConsoleGrant {
    kind_pat: Option<String>,
}

impl ConsoleGrant {
    pub(super) fn issued(actor: CharacterId, kind: Interaction, ticket: &str) -> Self {
        Self {
            kind_pat: (actor == CharacterId::Kind && kind == Interaction::Head)
                .then(|| ticket.to_owned()),
        }
    }

    pub(in crate::game_link::unity) fn reply(
        id: Option<&str>,
        result: Result<Self, &str>,
    ) -> Value {
        let mut reply = json!({
            "type":"console_invite_result", "id":id, "ok":result.is_ok(),
            "message":result.as_ref().err().copied().unwrap_or_default()
        });
        if let Ok(Self {
            kind_pat: Some(ticket),
        }) = result
        {
            reply["pat_fit"] = json!({"ticket":ticket, "lift_mm":12});
        }
        reply
    }
}

impl Peer {
    pub(in crate::game_link::unity) fn console_invite(
        &mut self,
        req: &Value,
        connection: Uuid,
        panel: Option<&Arc<crate::panel::Hub>>,
    ) -> Value {
        let id = req["id"].as_str().filter(|v| wire::guid(v));
        let result = id
            .and_then(|v| Uuid::parse_str(v).ok())
            .ok_or(INVALID)
            .and_then(|key| self.issue_console_offer(req, key, connection, panel));
        if let Err(reason) = &result {
            tracing::info!(reason, "Native console invitation declined");
        }
        ConsoleGrant::reply(id, result)
    }

    fn issue_console_offer(
        &mut self,
        req: &Value,
        key: Uuid,
        connection: Uuid,
        panel: Option<&Arc<crate::panel::Hub>>,
    ) -> Result<ConsoleGrant, &'static str> {
        use Interaction::*;
        let actor = req["character"]
            .as_str()
            .and_then(CharacterId::native)
            .ok_or("当前角色不支持这项互动。")?;
        let kind = match req["interaction"].as_str() {
            Some("gaze") => Gaze,
            Some("headpat") => Head,
            Some("facepat") => Face,
            Some("handhold") => Hold,
            Some("carry") => Carry,
            Some("kiss") => Kiss,
            _ => return Err(INVALID),
        };
        let seated = match req["pose"].as_str() {
            Some("standing") => false,
            Some("sitting") if kind == Hold => true,
            _ => return Err("请先让角色站稳。牵手也可在相邻座位并排坐稳后发起。"),
        };
        if req["ready"] != true {
            return Err(WAIT);
        }
        let link = self.link.as_ref().ok_or(wire::NOT_READY)?;
        let mut session = link.lock().map_err(|_| wire::STORAGE)?;
        let marker = session.bind()?.to_owned();
        if req["permit_session"].as_str() != Some(marker.as_str()) {
            return Err(wire::CHANGED);
        }
        if !self.first_click(super::Channel::Console, key) {
            return Err("这次点击已经处理过了。");
        }
        session.refresh()?;
        if session.pending.is_some() {
            return Err(WAIT);
        }
        if let Some(old) = &session.offer {
            if old.actor != actor && old.consumed {
                return Err("请先结束另一位角色的互动。");
            }
            if old.kind == Hold && old.consumed {
                return Err("请先按 E 松手。");
            }
            // Ready on the exact same actor means its native controller
            // reports no paired invitation or active sequence. Avoid writing
            // a stale hugdeny into the new offer's time window.
            if old.actor == actor && matches!(old.kind, Hug | Gaze) {
                if let Some(old) = session.offer.take() {
                    old.report(Phase::Unconfirmed);
                }
            } else if old.actor == actor && old.kind == kind && !old.consumed {
                return Err("这项邀请还在等待选择，请先查看互动菜单。");
            }
        }
        let proof = wire::verify_for(&session.transfer.root, &marker, actor, kind, now())?;
        if proof
            .hand
            .as_ref()
            .is_some_and(|h| (h.mode == "ready") != seated)
        {
            return Err(wire::HANDS);
        }
        session.cancel()?;
        let mut offer = Offer::create(&session.transfer.root, &marker, kind, &proof, now())?;
        offer.evidence = Some(
            Trail::new(key, actor, connection, panel, Default::default())
                .offer(kind.label(), &offer.id),
        );
        let grant = ConsoleGrant::issued(actor, kind, &offer.id);
        session.publish(offer, Arc::downgrade(link), "console");
        Ok(grant)
    }
}
