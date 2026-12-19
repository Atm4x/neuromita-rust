mod features {
    mod session { use rune::TextEdit; use neuromita::settings::Settings; }
    mod standard_controls { use rune::TextEdit; }
    mod mcp { use rune::Color; }
    mod web { use rune::ScrollPos; }
    mod knowledge { use rune_kit::Kit; }
    mod reminders { use rune::Key; }
    mod gallery { use rune::ImageCache; use crate::desktop::resource_state::FolderWork; }
    mod logs { use rune_kit::AnsiLog; use crate::desktop::log_reader::LogCursor; }
    mod releases { use rune::Tx; use crate::desktop::state::Page; }

    mod games { use crate::desktop_common::contracts::game::Request; use crate::desktop::state::State; use rune::AppHandle; }
    mod beat_cache { use rune::LiveText; use crate::desktop_common::contracts::Command; use crate::desktop::resource_state::FolderWork; }
    mod native_update { use rune::LiveText; use crate::desktop_common::contracts::NativeUpdateOperation; use crate::desktop::state::State; }
    mod dataset { use crate::desktop_common::contracts::dataset::Action; use rune_kit::ComboboxState; use crate::desktop::state::State; }
    mod presets { mod operations { use rune::SecretInput; use crate::desktop_common::contracts::PresetEditorAction; } mod parameters { use rune::FileDialogOptions; use crate::desktop::api_parameters; use crate::desktop::state::State; } mod connection { use rune_kit::headless::SelectState; use crate::desktop::api_state::ApiUi; } }
    mod local_voice {
        mod owner { use super::surface::VoiceSettingsSurface; use rune::TextEdit; use crate::desktop::components::scoped_combobox::ScopedComboboxState; }
        mod surface { use crate::desktop::state::State; }
    }
    mod telegram { use rune::AppHandle; use crate::desktop_common::contracts::RemoteVoiceAction; }
    mod cloud_voice { use rune::Tx; use crate::desktop_common::cloud_tasks::remote_message; }
    mod history { use rune::FileDialogOptions; use crate::desktop_common::contracts::CharacterHistoryAction; }
    mod inspector { use rune::Image; use crate::desktop_common::contracts::InspectorAction; }
    mod memory {
        use rune::Shape;
        use crate::desktop_common::contracts::CharacterMemoryAction;
        use crate::desktop::character_memory_graph::GraphBrowser;
    }
    mod character_profile {
        use rune::TextStyle;
        use crate::desktop_common::contracts::Command;
    }
    mod chat {
        mod operations {
            use rune::TextEdit;
            use crate::desktop_common::contracts::Command;
            use super::super::capture::CaptureFeature;
        }
        mod projection { use rune::RetainedRegion; }
        mod composer { use rune::StateAccess; }
    }
    mod capture {
        mod owner {
            use crate::desktop_common::contracts::capture::Action;
            use crate::desktop::components::scoped_combobox::ScopedComboboxState;
            use rune::ImageCache;
            use super::surface::CameraSettingsSurface;
            use crate::desktop::features::capture::CameraSettingsSurface;
        }
        mod surface {
            use crate::desktop_common::contracts::Command;
            use crate::desktop::state::State;
        }
    }
    mod model_browser {
        use crate::desktop_common::contracts::Command;
        use super::model_operations::HubOperations;
        use rune::StateAccess;
    }
    mod engine { use rune::Color; use crate::desktop_common::contracts::Command; }
    mod speech {
        mod microphone { use rune::TextEdit; }
        use crate::desktop::state::State as Root;
        use super::super::pages::sandbox;
        use super::other::Private;
        use crate::desktop_common::runtime::DesktopRuntime;
        use crate::desktop_common::contracts::Command;
        use rune::StateAccess;
    }
    mod other { use super::session::SessionSlot; struct Private; }
    mod model_operations {
        use rune::TextEdit;
        use crate::desktop_common::contracts::ChatOrigin;
        use super::super::numeric_policy;
    }
}

mod model_catalog {
    use crate::desktop::state::State;
    use super::features::speech;
    use rune::Runtime;
}

mod components {
    mod speech_surface { fn bypass(s: &State) { let _ = s.speech; let _ = s.chat; let _ = s.settings; } }
    mod scoped_slot { use rune::TextEdit; }
    mod scoped_combobox { use crate::desktop::state::State; use rune::StateAccess; }
    mod control_visuals { use super::super::features::speech; }
}

mod api_parameters { fn bypass(s: &State) { let _ = s.api_ui; } }
mod api_models { mod view { fn bypass(s: &State) { let _ = s.api_ui; } } }
mod api_routing { fn bypass(s: &State) { let _ = s.api_ui; } }
mod api_resilience { fn bypass(s: &State) { let _ = s.api_ui; } }
mod pages {
    mod voice_forms { fn bypass(s: &State) { let _ = s.cloud_voice_ui; } }
    mod engine { fn bypass(s: &State) { let _ = s.hub; let _ = s.engine_ui; } }
    mod hub { mod detail { fn bypass(s: &State) { let _ = s.engine_ui; } } }
    mod characters { fn bypass(s: &State) { let _ = s.characters_ui; let _ = s.api_ui; } }
    mod api_pipeline { fn bypass(s: &State) { let _ = s.api_ui; } }
    mod api { fn bypass(s: &State) { let _ = s.api_ui; } }
    mod sandbox { fn bypass(s: &State) { let _ = s.sandbox_ui; let _ = s.chat().composer(); let _ = s.chat().operations(); } mod inspector { fn bypass(s: &State) { let _ = s.engine_ui; let _ = s.games_ui; } } mod messages { fn bypass(s: &State) { let _ = s.sandbox_ui; } } mod message_media { fn bypass(s: &State) { let _ = s.sandbox_ui; } } }
    mod gallery { fn bypass(s: &State) { let _ = s.gallery_ui; } }
    mod home { fn bypass(s: &State) { let _ = s.release_ui; } }
    mod logs { fn bypass(s: &State) { let _ = s.log_ui; let _ = s.sandbox_ui; } }
    mod wiki { fn bypass(s: &State) { let _ = s.wiki_ui; } }
    mod settings { fn bypass(s: &State) { let _ = s.settings_ui.tab_scroll; let _ = s.pending_language; } }
    mod standard { fn bypass(s: &State) { let _ = s.mcp_ui; let _ = s.web_ui; let _ = s.knowledge_ui; let _ = s.reminders_ui; let _ = s.numeric_ui; let _ = s.beat_cache_folder_work; let _ = s.beat_ui; let _ = s.update_ui; } }
}

mod character_data { fn view(s: &State) { let _ = s.characters_ui; } }
