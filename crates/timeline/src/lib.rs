//! Immutable Timeline facts, witness-based knowledge and message projections.
//! No session mutation, repository, adapters or storage backend.

mod content;
mod event_index;
mod interaction;
mod knowledge;
mod message_history;
mod messages;
mod model;
mod projection;
mod provenance;
mod replies;
mod request_evidence;
mod selection;
pub mod view;
mod world;

pub use content::*;
pub use event_index::{EventSet, SharedEventMap};
pub use interaction::{InteractionRequest, LapRestRole, PlayerAction};
pub use knowledge::{KnowledgeChange, knowledge_change, knowledge_targets};
pub use message_history::MessageHistory;
pub use messages::*;
pub use model::*;
use neuromita_identity::EventId;
pub use projection::{character_view, knows, present_characters};
pub use provenance::*;
pub use replies::{accepted_reply_count, accepted_reply_request};
pub use request_evidence::{RequestEvidence, request_evidence};
pub use selection::{ActorKey, TimelineAdmission, TimelineSelection, TimelineTurn};
pub use world::{CharacterWorldProjection, ProjectedWorldEvent};
