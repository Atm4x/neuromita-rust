use std::rc::Rc;

use super::runtime::Command;
use super::{
    sandbox,
    view::{AppWindow, LocalModelChoice, SettingsUi, VoiceUi},
};
use neuromita::{
    ai_runtime::{
        AiService,
        runtime_status::{RuntimePhase, RuntimeSnapshot},
    },
    character::character_catalog,
    remote_voice::{RemoteVoiceConfig, RemoteVoicePreset},
    settings::{TtsBackend, TtsPreferences},
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VoicePreviewMode {
    Telegram,
    Local,
    Api,
}

impl VoicePreviewMode {
    pub fn parse(text: &str) -> Result<Self, String> {
        match text {
            "telegram" => Ok(Self::Telegram),
            "local" => Ok(Self::Local),
            "api" => Ok(Self::Api),
            _ => Err("--voice-preview expects telegram, local or api".into()),
        }
    }

    const fn index(self) -> i32 {
        match self {
            Self::Telegram => 0,
            Self::Local => 1,
            Self::Api => 2,
        }
    }
}

fn current_preset(ui: &VoiceUi) -> Result<RemoteVoicePreset, String> {
    let id: String = ui.get_api_preset_id().into();
    if id.is_empty() {
        return Err("Облачный профиль ещё не загружен".into());
    }
    let voices = ui.get_character_voice_ids().iter().collect::<Vec<_>>();
    let character_voice_ids = neuromita::character::CharacterId::ALL
        .into_iter()
        .enumerate()
        .filter_map(|(index, character)| {
            voices
                .get(index + 1)
                .map(|value| (character, value.to_string()))
        })
        .filter(|(_, value)| !value.is_empty())
        .collect();
    Ok(RemoteVoicePreset {
        id,
        name: ui.get_api_preset_name().into(),
        template_id: "fish_audio".into(),
        api_key: ui.get_api_key().into(),
        model: ui.get_api_model().into(),
        speed_percent: u16::try_from(ui.get_api_speed())
            .map_err(|_| "Некорректная скорость".to_owned())?,
        default_voice_id: voices.first().map(ToString::to_string).unwrap_or_default(),
        character_voice_ids,
    })
}

fn read(window: &AppWindow) -> Result<TtsPreferences, String> {
    let ui = window.global::<VoiceUi>();
    let value = TtsPreferences {
        enabled: ui.get_enabled(),
        backend: match ui.get_backend() {
            0 => TtsBackend::Telegram,
            1 => TtsBackend::Local,
            2 => TtsBackend::Api,
            _ => return Err("Неизвестный TTS backend".into()),
        },
        telegram_auto_connect: ui.get_telegram_auto_connect(),
        telegram_service: ui.get_telegram_service().into(),
        telegram_wait_seconds: ui
            .get_telegram_wait()
            .parse()
            .map_err(|_| "Некорректное время ожидания Telegram")?,
        telegram_interval_seconds: ui
            .get_telegram_interval()
            .parse()
            .map_err(|_| "Некорректный интервал Telegram")?,
        local_model_id: ui.get_selected_model_id().into(),
        local_language: ui.get_local_language().into(),
        local_auto_load: ui.get_local_auto_load(),
        local_lazy_init: ui.get_local_lazy_init(),
        api_profile: "fish_audio".into(),
        api_model: ui.get_api_model().into(),
        api_speed_percent: ui
            .get_api_speed()
            .try_into()
            .map_err(|_| "Некорректная скорость TTS")?,
        default_voice_id: String::new(),
        character_voice_ids: Default::default(),
    };
    value.validate_for_ui()?;
    Ok(value)
}

trait ValidateTtsUi {
    fn validate_for_ui(&self) -> Result<(), String>;
}
impl ValidateTtsUi for TtsPreferences {
    fn validate_for_ui(&self) -> Result<(), String> {
        if self.telegram_wait_seconds == 0
            || self.telegram_wait_seconds > 600
            || self.telegram_interval_seconds > 600
            || !(50..=200).contains(&self.api_speed_percent)
        {
            return Err("Значения TTS вне допустимого диапазона".into());
        }
        Ok(())
    }
}

pub fn bind(window: &AppWindow, dispatch: Rc<dyn Fn(Command)>) {
    let ui = window.global::<VoiceUi>();
    let weak = window.as_weak();
    let send = dispatch.clone();
    ui.on_select_local_model(move |choice| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let ui = window.global::<VoiceUi>();
        if ui.get_pending_local_model().model_id.is_empty()
            && let Some(current) = ui.get_local_choices().iter().find(|current| {
                !current.disabled
                    && current.model_id == choice.model_id
                    && current.revision == choice.revision
            })
        {
            ui.set_pending_local_model(current);
            send(Command::SelectSpeechModel(
                AiService::Tts,
                neuromita::settings::SpeechModelReference::rust(
                    choice.model_id.as_str(),
                    choice.revision.as_str(),
                ),
            ));
        }
    });
    let weak = window.as_weak();
    let send = dispatch.clone();
    ui.on_select_voice_set(move |choice| {
        if let Some(window) = weak.upgrade() {
            let ui = window.global::<VoiceUi>();
            if ui.get_pending_voice_set().model_id.is_empty()
                && let Some(current) = ui.get_voice_sets().iter().find(|current| {
                    !current.disabled
                        && current.model_id == choice.model_id
                        && current.revision == choice.revision
                })
            {
                ui.set_pending_voice_set(current);
                send(Command::SelectVoiceSet(
                    neuromita::ai_runtime::voice_set::VoiceSetReference {
                        id: choice.model_id.into(),
                        revision: choice.revision.into(),
                    },
                ));
            }
        }
    });
    let weak = window.as_weak();
    let send = dispatch.clone();
    ui.on_refresh_voice_sets(move || {
        if let Some(window) = weak.upgrade() {
            let ui = window.global::<VoiceUi>();
            if !ui.get_distribution_busy() {
                ui.set_distribution_busy(true);
                ui.set_distribution_confirmation("".into());
                send(Command::RefreshVoiceSets);
            }
        }
    });
    let weak = window.as_weak();
    let send = dispatch.clone();
    ui.on_preview_voice_set(move |choice| {
        if let Some(window) = weak.upgrade() {
            let ui = window.global::<VoiceUi>();
            if !ui.get_distribution_busy()
                && ui.get_available_sets().iter().any(|current| {
                    current.model_id == choice.model_id && current.revision == choice.revision
                })
            {
                ui.set_distribution_busy(true);
                ui.set_distribution_confirmation("".into());
                ui.set_distribution_label(choice.label);
                send(Command::PreviewVoiceSet(
                    neuromita::ai_runtime::voice_set::VoiceSetReference {
                        id: choice.model_id.into(),
                        revision: choice.revision.into(),
                    },
                ));
            }
        }
    });
    let weak = window.as_weak();
    let send = dispatch.clone();
    ui.on_install_voice_set(move || {
        if let Some(window) = weak.upgrade() {
            let ui = window.global::<VoiceUi>();
            if !ui.get_distribution_busy()
                && !ui.get_distribution_confirmation().is_empty()
                && !window.get_native_download_active()
            {
                ui.set_distribution_busy(true);
                send(Command::InstallVoiceSet(
                    neuromita::ai_runtime::voice_set::VoiceSetReference {
                        id: ui.get_distribution_set_id().into(),
                        revision: ui.get_distribution_set_revision().into(),
                    },
                    ui.get_distribution_confirmation().into(),
                ));
                ui.set_distribution_confirmation("".into());
            }
        }
    });
    let weak = window.as_weak();
    let send = dispatch.clone();
    ui.on_import_voice_set(move || {
        if let Some(window) = weak.upgrade() {
            let ui = window.global::<VoiceUi>();
            if !ui.get_distribution_busy() && !window.get_native_download_active() {
                ui.set_distribution_busy(true);
                ui.set_distribution_confirmation("".into());
                send(Command::ImportVoiceSet(std::path::PathBuf::from(
                    ui.get_archive_path().as_str(),
                )));
            }
        }
    });
    let weak = window.as_weak();
    let send = dispatch.clone();
    ui.on_export_voice_set(move || {
        if let Some(window) = weak.upgrade() {
            let ui = window.global::<VoiceUi>();
            if !ui.get_distribution_busy()
                && !window.get_native_download_active()
                && !ui.get_selected_set_id().is_empty()
            {
                ui.set_distribution_busy(true);
                ui.set_distribution_confirmation("".into());
                send(Command::ExportVoiceSet(
                    neuromita::ai_runtime::voice_set::VoiceSetReference {
                        id: ui.get_selected_set_id().into(),
                        revision: ui.get_selected_set_revision().into(),
                    },
                    std::path::PathBuf::from(ui.get_archive_path().as_str()),
                ));
            }
        }
    });
    let weak = window.as_weak();
    let send = dispatch.clone();
    ui.on_persist(move || {
        if let Some(window) = weak.upgrade() {
            match read(&window) {
                Ok(value) => {
                    send(Command::SaveTts(value));
                    let ui = window.global::<VoiceUi>();
                    if ui.get_backend() == 2 && !ui.get_api_preset_id().is_empty() {
                        match current_preset(&ui) {
                            Ok(preset) => send(Command::RemoteVoice(
                                super::runtime::RemoteVoiceAction::Save(preset),
                            )),
                            Err(error) => window
                                .global::<SettingsUi>()
                                .set_settings_error(error.into()),
                        }
                    }
                }
                Err(error) => window
                    .global::<SettingsUi>()
                    .set_settings_error(error.into()),
            }
        }
    });
    let weak = window.as_weak();
    let send = dispatch.clone();
    ui.on_telegram_connect(move || {
        if let Some(window) = weak.upgrade() {
            let ui = window.global::<VoiceUi>();
            send(Command::TelegramConnect {
                api_id: ui.get_telegram_api_id().into(),
                api_hash: ui.get_telegram_api_hash().into(),
                phone: ui.get_telegram_phone().into(),
            });
        }
    });
    let send = dispatch.clone();
    ui.on_telegram_submit_code(move |code| send(Command::TelegramCode(code.into())));
    let send = dispatch.clone();
    ui.on_telegram_submit_password(move |password| {
        send(Command::TelegramPassword(password.into()));
    });
    let send = dispatch.clone();
    ui.on_telegram_disconnect(move || send(Command::TelegramDisconnect));
    let weak = window.as_weak();
    ui.on_toggle_enabled(move |_| {
        if let Some(window) = weak.upgrade() {
            window.global::<VoiceUi>().invoke_persist();
        }
    });
    let weak = window.as_weak();
    let send = dispatch.clone();
    ui.on_local_initialize(move || {
        if let Some(window) = weak.upgrade() {
            let ui = window.global::<VoiceUi>();
            if ui.get_local_model_available() && !ui.get_local_model_starting() {
                send(Command::StartLocalTts);
            }
        }
    });
    let send = dispatch.clone();
    let voice_window = window.as_weak();
    ui.on_voice_id_changed(move |character, value| {
        let id = if character == -1 {
            Some(None)
        } else {
            usize::try_from(character)
                .ok()
                .and_then(|index| neuromita::character::CharacterId::ALL.get(index))
                .copied()
                .map(Some)
        };
        let Some(window) = voice_window.upgrade() else {
            return;
        };
        let Some(id) = id else {
            window
                .global::<SettingsUi>()
                .set_settings_error("Invalid character selection".into());
            return;
        };
        let ui = window.global::<VoiceUi>();
        if ui.get_backend() == 2 && !ui.get_api_preset_id().is_empty() {
            let mut voices = ui
                .get_character_voice_ids()
                .iter()
                .collect::<Vec<SharedString>>();
            if let Ok(row) = usize::try_from(character + 1)
                && let Some(entry) = voices.get_mut(row)
            {
                *entry = value.clone();
            }
            ui.set_character_voice_ids(ModelRc::new(VecModel::from(voices)));
            ui.set_voice_id(value);
            match current_preset(&ui) {
                Ok(preset) => send(Command::RemoteVoice(
                    super::runtime::RemoteVoiceAction::Save(preset),
                )),
                Err(error) => window
                    .global::<SettingsUi>()
                    .set_settings_error(error.into()),
            }
        } else {
            send(Command::SaveCharacterVoice(id, value.into()));
        }
    });
    let weak = window.as_weak();
    ui.on_select_character(move |character| {
        if let Some(window) = weak.upgrade() {
            let ui = window.global::<VoiceUi>();
            let value = usize::try_from(character + 1)
                .ok()
                .and_then(|index| ui.get_character_voice_ids().row_data(index))
                .unwrap_or_default();
            ui.set_character(character);
            ui.set_voice_id(value);
        }
    });
    let weak = window.as_weak();
    let send = dispatch.clone();
    ui.on_api_profile_save(move || {
        if let Some(window) = weak.upgrade() {
            match current_preset(&window.global::<VoiceUi>()) {
                Ok(preset) => send(Command::RemoteVoice(
                    super::runtime::RemoteVoiceAction::Save(preset),
                )),
                Err(error) => window
                    .global::<SettingsUi>()
                    .set_settings_error(error.into()),
            }
        }
    });
    let weak = window.as_weak();
    let send = dispatch.clone();
    ui.on_api_profile_select(move |label| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let ui = window.global::<VoiceUi>();
        let ids = ui.get_api_preset_ids();
        let index = ui.get_api_profiles().iter().position(|name| name == label);
        if let Some(id) = index.and_then(|index| ids.row_data(index)) {
            match current_preset(&ui) {
                Ok(preset) => send(Command::RemoteVoice(
                    super::runtime::RemoteVoiceAction::SelectWithSave(id.into(), preset),
                )),
                Err(error) => window
                    .global::<SettingsUi>()
                    .set_settings_error(error.into()),
            }
        }
    });
    let send = dispatch.clone();
    ui.on_api_profile_add(move || {
        send(Command::RemoteVoice(super::runtime::RemoteVoiceAction::Add))
    });
    let send = dispatch.clone();
    ui.on_api_profile_delete(move || {
        send(Command::RemoteVoice(
            super::runtime::RemoteVoiceAction::Delete,
        ))
    });
    let weak = window.as_weak();
    let send = dispatch.clone();
    ui.on_voice_test(move |text, character| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let preset = match current_preset(&window.global::<VoiceUi>()) {
            Ok(preset) => preset,
            Err(error) => {
                window
                    .global::<SettingsUi>()
                    .set_settings_error(error.into());
                return;
            }
        };
        let target = usize::try_from(character)
            .ok()
            .and_then(|index| neuromita::character::CharacterId::ALL.get(index))
            .copied();
        send(Command::RemoteVoice(
            super::runtime::RemoteVoiceAction::Preview(text.into(), target, preset),
        ));
    });
    let send = dispatch.clone();
    ui.on_voice_test_cancel(move || {
        send(Command::RemoteVoice(
            super::runtime::RemoteVoiceAction::Cancel,
        ))
    });
    let weak = window.as_weak();
    let send = dispatch.clone();
    ui.on_refresh_models(move || {
        if weak.upgrade().is_some() {
            send(Command::RefreshSpeechInventory);
        }
    });
    let weak = window.as_weak();
    ui.on_open_engine_settings(move || {
        if let Some(window) = weak.upgrade() {
            window.global::<SettingsUi>().set_section(6);
        }
    });
}

pub fn render(window: &AppWindow, speech: &neuromita::settings::SpeechSettings) {
    let settings = &speech.tts;
    let ui = window.global::<VoiceUi>();
    ui.set_enabled(settings.enabled);
    ui.set_backend(match settings.backend {
        TtsBackend::Telegram => 0,
        TtsBackend::Local => 1,
        TtsBackend::Api => 2,
    });
    ui.set_telegram_auto_connect(settings.telegram_auto_connect);
    ui.set_telegram_service(settings.telegram_service.clone().into());
    ui.set_telegram_wait(settings.telegram_wait_seconds.to_string().into());
    ui.set_telegram_interval(settings.telegram_interval_seconds.to_string().into());
    let selected = speech.model_for(AiService::Tts).filter(|model| {
        model.implementation == neuromita::ai_runtime::model_identity::WorkerImplementation::Rust
    });
    ui.set_selected_model_id(
        selected
            .as_ref()
            .map(|model| model.model_id.as_str())
            .unwrap_or_default()
            .into(),
    );
    ui.set_selected_revision(
        selected
            .as_ref()
            .and_then(|model| model.source_key())
            .unwrap_or_default()
            .into(),
    );
    reconcile_local_choice(&ui);
    ui.set_selected_set_id(
        speech
            .voice_set
            .as_ref()
            .map(|set| set.id.as_str())
            .unwrap_or_default()
            .into(),
    );
    ui.set_selected_set_revision(
        speech
            .voice_set
            .as_ref()
            .map(|set| set.revision.as_str())
            .unwrap_or_default()
            .into(),
    );
    reconcile_voice_set(&ui);
    ui.set_local_language(settings.local_language.clone().into());
    ui.set_local_auto_load(settings.local_auto_load);
    ui.set_local_lazy_init(settings.local_lazy_init);
    if ui.get_api_preset_id().is_empty() {
        let ids = (-1..neuromita::character::CharacterId::ALL.len() as i32)
            .map(|id| {
                if id == -1 {
                    settings.default_voice_id.clone()
                } else {
                    settings
                        .character_voice_ids
                        .get(&neuromita::character::CharacterId::ALL[id as usize])
                        .cloned()
                        .unwrap_or_default()
                }
                .into()
            })
            .collect::<Vec<_>>();
        ui.set_character_voice_ids(ModelRc::new(VecModel::from(ids)));
        let current = ui.get_character();
        ui.set_voice_id(
            if current == -1 {
                settings.default_voice_id.clone()
            } else {
                usize::try_from(current)
                    .ok()
                    .and_then(|index| neuromita::character::CharacterId::ALL.get(index))
                    .and_then(|id| settings.character_voice_ids.get(id))
                    .cloned()
                    .unwrap_or_default()
            }
            .into(),
        );
    }
}

fn reconcile_local_choice(ui: &VoiceUi) {
    let selected = ui.get_local_choices().iter().find(|choice| {
        choice.model_id == ui.get_selected_model_id()
            && choice.revision == ui.get_selected_revision()
    });
    ui.set_local_model(
        selected
            .as_ref()
            .map(|choice| choice.label.clone())
            .unwrap_or_default(),
    );
    ui.set_local_model_badge(
        selected
            .as_ref()
            .map(|choice| choice.badge.clone())
            .unwrap_or_default(),
    );
    ui.set_local_model_available(selected.as_ref().is_some_and(|choice| !choice.disabled));
    ui.set_local_status(if selected.as_ref().is_some_and(|choice| choice.disabled) {
        "Модель установлена. Настройте её бэкенд в AI Hub.".into()
    } else if selected.is_some() {
        "Установлена".into()
    } else if !ui.get_selected_model_id().is_empty() {
        "Выбранная модель недоступна. Проверьте ресурсы в AI Hub.".into()
    } else if ui.get_local_choices().row_count() == 0 {
        "Нет готовых локальных моделей. Проверьте веса и бэкенд в AI Hub.".into()
    } else {
        "Модель не выбрана или недоступна".into()
    });
}

pub fn installed_choices(
    catalog: &neuromita::ai_runtime::native_worker_package::IndexedCatalog,
    service: AiService,
) -> ModelRc<LocalModelChoice> {
    ModelRc::new(VecModel::from(
        neuromita::presentation::ai_hub_catalog::indexed_speech_choices(catalog, service)
            .into_iter()
            .filter_map(|choice| {
                let revision = choice.identity.source_key()?.to_owned();
                Some(LocalModelChoice {
                    disabled: !choice.selectable,
                    badge: if choice.selectable {
                        choice
                            .backend
                            .map(|backend| match backend {
                                neuromita::ai_runtime::native_model::NativeBackend::Flex => {
                                    "CPU".to_owned()
                                }
                                other => other.as_str().to_uppercase(),
                            })
                            .unwrap_or_default()
                            .into()
                    } else {
                        "Настроить в AI Hub".into()
                    },
                    label: choice.title.into(),
                    model_id: choice.identity.model_id.into(),
                    revision: revision.into(),
                })
            })
            .collect::<Vec<_>>(),
    ))
}

fn reconcile_voice_set(ui: &VoiceUi) {
    ui.set_voice_set_label(
        ui.get_voice_sets()
            .iter()
            .find(|choice| {
                choice.model_id == ui.get_selected_set_id()
                    && choice.revision == ui.get_selected_set_revision()
            })
            .map(|choice| choice.label)
            .unwrap_or_default(),
    );
}

pub fn indexed_inventory(
    window: &AppWindow,
    catalog: &neuromita::ai_runtime::native_worker_package::IndexedCatalog,
) {
    let ui = window.global::<VoiceUi>();
    let choices = installed_choices(catalog, AiService::Tts);
    ui.set_local_choices(choices);
    ui.set_voice_sets(ModelRc::new(VecModel::from(
        catalog
            .voice_sets
            .iter()
            .map(|set| LocalModelChoice {
                disabled: false,
                badge: Default::default(),
                label: format!(
                    "{}, {}, {}, {}",
                    set.name,
                    set.locale,
                    set.version,
                    if set.catalog_verified {
                        "Из каталога"
                    } else {
                        "Локальный"
                    }
                )
                .into(),
                model_id: set.identity.id.as_str().into(),
                revision: set.identity.revision.as_str().into(),
            })
            .collect::<Vec<_>>(),
    )));
    ui.set_available_sets(ModelRc::new(VecModel::from(
        catalog
            .available_voice_sets
            .iter()
            .map(|set| LocalModelChoice {
                disabled: false,
                badge: Default::default(),
                label: format!("{}, {}, {}", set.name, set.locale, set.version).into(),
                model_id: set.identity.id.as_str().into(),
                revision: set.identity.revision.as_str().into(),
            })
            .collect::<Vec<_>>(),
    )));
    reconcile_voice_set(&ui);
    reconcile_local_choice(&ui);
}

pub fn voice_set_update(
    window: &AppWindow,
    result: Result<super::runtime::VoiceSetUpdate, String>,
) {
    use super::runtime::VoiceSetUpdate;
    let ui = window.global::<VoiceUi>();
    ui.set_distribution_busy(false);
    ui.set_distribution_confirmation("".into());
    match result {
        Ok(VoiceSetUpdate::Exported) => ui.set_distribution_status("Архив набора сохранён".into()),
        Ok(VoiceSetUpdate::Refreshed) => {
            ui.set_distribution_status("Каталог наборов обновлён".into())
        }
        Ok(VoiceSetUpdate::Requested) => ui.set_distribution_status(
            "Установка запущена. После завершения выберите установленный набор.".into(),
        ),
        Ok(VoiceSetUpdate::Plan(plan)) => {
            let covered =
                neuromita::character::CharacterId::ALL.len() - plan.missing_characters.len();
            ui.set_distribution_status(
                format!(
                    "Загрузка: {} байт, файлов: {}, персонажей: {}/{}",
                    plan.download_bytes,
                    plan.missing_files.len(),
                    covered,
                    neuromita::character::CharacterId::ALL.len()
                )
                .into(),
            );
            if covered > 0 {
                ui.set_distribution_confirmation(plan.confirmation().into());
                ui.set_distribution_set_id(plan.identity.id.into());
                ui.set_distribution_set_revision(plan.identity.revision.into());
            }
        }
        Err(error) => ui.set_distribution_status(error.into()),
    }
}

pub fn initialize_options(window: &AppWindow) {
    let ui = window.global::<VoiceUi>();
    ui.set_local_languages(ModelRc::new(VecModel::from(vec![
        "ru".into(),
        "en".into(),
        "auto".into(),
    ])));
    ui.set_telegram_status("Telegram не подключён".into());
}

pub fn preview(window: &AppWindow, mode: VoicePreviewMode) {
    sandbox::render_catalog(window, character_catalog().collect());
    window.global::<SettingsUi>().set_section(3);
    let ui = window.global::<VoiceUi>();
    ui.set_backend(mode.index());
    ui.set_enabled(false);
    ui.set_telegram_service("@silero_voice_bot".into());
    ui.set_telegram_wait("12".into());
    ui.set_telegram_interval("2".into());
    ui.set_telegram_status("Telegram не подключён".into());
    ui.set_local_choices(ModelRc::new(VecModel::from(vec![
        LocalModelChoice {
            disabled: false,
            badge: Default::default(),
            label: "Edge-TTS + RVC (CUDA)".into(),
            ..Default::default()
        },
        LocalModelChoice {
            disabled: false,
            badge: Default::default(),
            label: "Edge-TTS".into(),
            ..Default::default()
        },
    ])));
    ui.set_local_model("Edge-TTS + RVC (CUDA)".into());
    ui.set_local_languages(ModelRc::new(VecModel::from(vec!["ru".into(), "en".into()])));
    ui.set_local_language("ru".into());
    ui.set_local_status("Требуется инициализация".into());
    ui.set_api_profiles(ModelRc::new(VecModel::from(vec!["Fish Audio".into()])));
    ui.set_api_profile("Fish Audio".into());
    ui.set_api_models(ModelRc::new(VecModel::from(vec!["s2.1-pro-free".into()])));
    ui.set_api_model("s2.1-pro-free".into());
    ui.set_api_speed(100);
    ui.set_character(0);
    ui.set_voice_id("demo-voice-identifier".into());
}

pub fn runtime_status(window: &AppWindow, snapshot: &RuntimeSnapshot) {
    let service = snapshot.service(AiService::Tts);
    let ui = window.global::<VoiceUi>();
    let active = service
        .active_model
        .as_ref()
        .filter(|_| service.phase == RuntimePhase::ModelReady);
    ui.set_active_local_model_id(
        active
            .map(|model| model.plugin_id.as_str())
            .unwrap_or_default()
            .into(),
    );
    ui.set_active_local_revision(
        active
            .and_then(|model| model.asset_revision.as_deref())
            .unwrap_or_default()
            .into(),
    );
    ui.set_local_model_starting(service.phase == RuntimePhase::Starting);
    ui.set_runtime_status(super::speech_status::describe(&service).into());
}

pub fn render_remote(window: &AppWindow, config: &RemoteVoiceConfig) {
    let ui = window.global::<VoiceUi>();
    let names = config
        .presets
        .iter()
        .map(|p| format!("{} ({})", p.name, &p.id[..8]).into())
        .collect::<Vec<SharedString>>();
    let ids = config
        .presets
        .iter()
        .map(|p| p.id.clone().into())
        .collect::<Vec<SharedString>>();
    let selected = config
        .presets
        .iter()
        .position(|p| p.id == config.active_id)
        .unwrap_or(0);
    let Some(preset) = config.presets.get(selected) else {
        return;
    };
    let label = names.get(selected).cloned().unwrap_or_default();
    ui.set_api_profiles(ModelRc::new(VecModel::from(names)));
    ui.set_api_preset_ids(ModelRc::new(VecModel::from(ids)));
    ui.set_api_profile(label);
    ui.set_api_preset_id(preset.id.clone().into());
    ui.set_api_preset_name(preset.name.clone().into());
    ui.set_api_key(preset.api_key.clone().into());
    ui.set_api_model(preset.model.clone().into());
    ui.set_api_speed(i32::from(preset.speed_percent));
    ui.set_api_models(ModelRc::new(VecModel::from(
        neuromita::remote_voice::MODEL_IDS
            .iter()
            .copied()
            .map(Into::into)
            .collect::<Vec<SharedString>>(),
    )));
    let voices = std::iter::once(preset.default_voice_id.clone())
        .chain(
            neuromita::character::CharacterId::ALL
                .into_iter()
                .map(|id| {
                    preset
                        .character_voice_ids
                        .get(&id)
                        .cloned()
                        .unwrap_or_default()
                }),
        )
        .map(Into::into)
        .collect::<Vec<SharedString>>();
    ui.set_character_voice_ids(ModelRc::new(VecModel::from(voices.clone())));
    let chosen = usize::try_from(ui.get_character() + 1).unwrap_or(0);
    ui.set_voice_id(voices.get(chosen).cloned().unwrap_or_default());
}

pub fn remote_status(window: &AppWindow, message: &str, busy: bool) {
    let ui = window.global::<VoiceUi>();
    ui.set_remote_status(message.into());
    ui.set_remote_preview_busy(busy);
}

#[cfg(test)]
mod tests {
    use super::VoicePreviewMode;

    #[test]
    fn preview_modes_are_explicit() {
        assert_eq!(
            VoicePreviewMode::parse("api").unwrap(),
            VoicePreviewMode::Api
        );
        assert_eq!(
            VoicePreviewMode::parse("local").unwrap(),
            VoicePreviewMode::Local
        );
        assert_eq!(
            VoicePreviewMode::parse("telegram").unwrap(),
            VoicePreviewMode::Telegram
        );
        assert!(VoicePreviewMode::parse("other").is_err());
    }
}
