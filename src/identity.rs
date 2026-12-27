pub use neuromita_identity::{
    ActorId, BranchId, CharacterId, EventId, GameId, RequestId, SessionId,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HardcoreTurnScope {
    pub(crate) session_id: SessionId,
    pub(crate) branch_id: BranchId,
    pub(crate) actor_instance_id: String,
    pub(crate) character_id: CharacterId,
    pub(crate) epoch: u64,
}
