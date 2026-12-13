pub mod adapters;
pub mod agent_ipc;
pub mod ai_runtime;
pub mod api;
pub mod app;
pub mod audio;
pub mod character;
pub mod diagnostics;
pub mod export_publication;
pub mod document_revision;
pub mod finetune;
pub mod game_context;
pub mod game_link;
pub mod games;
pub mod generation;
mod identity;
mod interaction;
pub mod knowledge;
pub mod launcher;
pub mod lifecycle;
pub mod localization;
#[cfg(feature = "mcp")]
pub mod mcp;
pub mod music;
pub mod prompts;
// Administrative workflows are contract-tested; an authenticated control route is not yet wired.
#[cfg_attr(not(test), allow(dead_code))]
mod maintenance;
pub mod migration;
pub mod onboarding;
pub mod portable;
pub mod presentation;
#[cfg(feature = "sqlite-system")]
pub mod recovery_inventory;
#[cfg(feature = "sqlite-system")]
pub mod recovery_snapshot;
pub mod reminders;
pub mod request;
pub mod radix_index;
mod runtime;
pub mod server;
pub mod settings;
pub mod telegram_admin;
pub mod telegram_sidecar;
pub mod telegram_voice;
pub mod timeline;
pub mod voice;

pub use character::memory;
pub use interaction::UserInput;
pub mod turn;
pub mod updater;

pub mod releases;
pub mod remote_voice;
pub mod download_sources;
pub mod version;
pub mod video_capture;

mod vision;
