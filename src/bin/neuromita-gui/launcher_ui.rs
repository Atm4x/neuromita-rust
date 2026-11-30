use neuromita::{
    launcher::{LauncherConfig, OwnedProcessState},
    localization::{LocalizedText, i18n},
};

pub struct LauncherUi {
    controller: neuromita::launcher::LauncherController,
}
impl LauncherUi {
    pub fn new(
        config: LauncherConfig,
        window: slint::Weak<super::view::AppWindow>,
    ) -> std::io::Result<Self> {
        let controller = neuromita::launcher::LauncherController::start(config, move |update| {
            let _ = window.upgrade_in_event_loop(move |window| {
                window.set_launcher_inspected(true);
                window.set_unity_installed(update.installed);
                window.set_unity_version(update.installed_version.unwrap_or_default().into());
                window.set_game_running(matches!(update.state, OwnedProcessState::Running { .. }));
                window.set_game_running_external(update.external_running);
                window.set_launcher_busy(update.busy);
                window.set_launcher_error(update.error.unwrap_or_default().into());
            });
        })?;
        Ok(Self { controller })
    }
    pub fn toggle_play(&mut self) -> LocalizedText {
        self.submit(neuromita::launcher::LauncherCommand::Toggle)
    }
    pub fn open_location(&self) -> LocalizedText {
        self.submit(neuromita::launcher::LauncherCommand::OpenLocation)
    }
    fn submit(&self, command: neuromita::launcher::LauncherCommand) -> LocalizedText {
        match self.controller.submit(command) {
            Ok(()) => i18n("launcher.game.queued", "Команда лаунчера принята."),
            Err(error) => i18n(
                "launcher.game.operation-error",
                "Не удалось запустить или остановить игру: {error}",
            )
            .arg("error", error),
        }
    }
    pub fn shutdown(&mut self) -> Result<(), String> {
        self.controller.shutdown()
    }
}

pub use crate::desktop_common::launcher_config::load_config;
