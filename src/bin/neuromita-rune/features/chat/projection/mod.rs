//! Immutable, selection-scoped conversation projection and derived indexes.
mod history;
mod conversation;
mod requests;
pub(in crate::desktop) use conversation::{ConversationUi, Observation as ConversationObservation};
pub(in crate::desktop) use requests::RequestPhase;
pub(in crate::desktop) use history::{HistoryRowKind, HistoryRows};
