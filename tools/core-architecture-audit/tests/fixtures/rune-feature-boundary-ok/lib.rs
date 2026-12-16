mod features {
    mod session { use uuid::Uuid; }
    mod standard_controls { use neuromita::settings::AppSettings; use neuromita::presentation::StandardSettingsEdit; }
    mod mcp { use neuromita::settings::McpSettings; use neuromita::mcp::McpStatus; }
    mod web { use neuromita::generation::ToolSettings; }
    mod knowledge { use neuromita::settings::HistoryGenerationMode; }
    mod reminders { use neuromita::reminders::TimeZoneId; }
    mod gallery { use std::path::PathBuf; use uuid::Uuid; }
    mod logs { use std::collections::VecDeque; use uuid::Uuid; }
    mod releases { use neuromita::presentation::ReleasesSnapshot; use std::sync::Arc; }

    mod games { use crate::desktop_common::contracts::game::{Scope, Completion}; use neuromita::presentation::GameSnapshot; }
    mod beat_cache { use neuromita::game_link::BeatCacheView; use neuromita::settings::BeatSettings; use uuid::Uuid; }
    mod native_update { use neuromita::updater::check::NativeDownloadResult; use uuid::Uuid; }
    mod dataset { use crate::desktop_common::contracts::dataset::{ActiveDataset, DatasetView, Query}; use rune::TextEdit; }
    mod presets { mod operations { use neuromita::generation::PresetId; } mod parameters { use rune::TextEdit; fn edit() { rune::TextEdit::new(""); } } mod connection { use super::parameters; use rune::{TextEdit, SecretInput}; fn secret() { rune::SecretInput::new(""); } } }
    mod local_voice {
        mod owner { use neuromita::settings::AppSettings; }
        mod surface { use crate::desktop::components::scoped_combobox::ScopedComboboxState; }
    }
    mod telegram { use rune::{TextEdit, SecretInput}; }
    mod cloud_voice { use rune::{TextEdit, SecretInput}; use neuromita::remote_voice::RemoteVoiceConfiguration; }
    mod history { use super::session::SessionSlot; use rune::TextEdit; use neuromita::presentation::ConversationHistoryPage; }
    mod inspector { use super::session::SessionSlot; use rune::TextEdit; use neuromita::presentation::character_inspector::InspectorSnapshot; }
    mod memory { use super::session::SessionSlot;
        use rune::TextEdit;
        use crate::desktop_common::contracts::MemoryMaintenancePlan;
    }
    mod chat {
        mod operations { use crate::desktop_common::contracts::ChatOrigin; }
        mod composer { use rune::TextEdit; fn editor() { rune::TextEdit::new(""); } }
        mod projection { use neuromita::presentation::ConversationSnapshot; }
    }
    mod capture {
        mod owner {
            use crate::desktop_common::contracts::ChatOrigin;
            use crate::desktop_common::contracts::capture::View;
        }
        mod surface {
            use crate::desktop::components::scoped_combobox::ScopedComboboxState;
            use crate::desktop::components::scoped_slot::ScopedSlot;
        }
    }
    mod model_browser {
        use crate::desktop::model_catalog::ModelCatalog;
        use rune::TextEdit;
    }
    mod speech {
        use crate::desktop_common::contracts::ChatOrigin;
        use super::super::numeric_policy::parse_decimal;
        use self::private::Draft;
        use rune::TextEdit;
        pub(in crate::desktop) struct SpeechFeature;
        mod private { pub struct Draft; }
    }
}

mod model_catalog {
    use neuromita::ai_runtime::AiService;
    struct ModelCatalog;
    mod choices { use super::ModelCatalog; }
}

mod components {
    mod scoped_slot { pub struct ScopedSlot; }
    mod scoped_combobox { use super::scoped_slot::ScopedSlot; use rune::TextEdit; }
    mod control_visuals { use crate::desktop::theme::*; }
}

mod pages {
    mod gallery {
        fn view(s: &State) { let _ = s.gallery_read(); }
        #[test] fn fixture() { let _ = s.gallery_ui; }
    }
    mod sandbox { fn view(s: &State) { let _ = s.inspector_read(); } mod inspector { fn view(s: &State) { let _ = s.session_read(); } } }
    mod logs { fn view(s: &State) { let _ = s.logs_read(); } }
    mod settings { fn view(s: &State) { let _ = s.settings_navigation(); } }
}

mod character_data { impl State { fn data_read(&self) { let _ = self.characters_ui; } } fn view(s: &State) { let _ = s.data_read(); } }
