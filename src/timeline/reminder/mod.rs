//! Canonical reminder projection, effect encoding and staged resolution over Timeline facts.
mod effects;
mod projection;
mod resolve;
pub(crate) use effects::*;
pub(crate) use projection::{ReminderProjection, prompt_reminders_at};
pub(crate) use resolve::{resolve_requests, resolve_tool};
