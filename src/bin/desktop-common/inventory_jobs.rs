use super::contracts::Update;
use neuromita::{audio::input_catalog::AudioInputDevice, presentation::AudioInputPresenter};
use tokio::task::JoinSet;

async fn hardware_snapshot() -> Update {
    let inventory =
        tokio::task::spawn_blocking(neuromita::ai_runtime::system_hardware::SystemHardware::detect)
            .await
            .unwrap_or_else(
                |error| neuromita::ai_runtime::system_hardware::SystemHardware {
                    adapters: Vec::new(),
                    errors: vec![error.to_string()],
                },
            );
    Update::Hardware(neuromita::presentation::hardware::HardwarePresenter::present(inventory))
}

pub(super) struct InventoryJobs {
    audio: AudioInputPresenter,
    devices: JoinSet<Result<Vec<AudioInputDevice>, String>>,
    hardware: JoinSet<Update>,
    last_devices: Option<Vec<AudioInputDevice>>,
}

impl InventoryJobs {
    pub(super) fn new(audio: AudioInputPresenter) -> Self {
        let mut jobs = Self {
            audio,
            devices: JoinSet::new(),
            hardware: JoinSet::new(),
            last_devices: None,
        };
        jobs.refresh_hardware();
        jobs
    }

    pub(super) fn refresh_hardware(&mut self) {
        if self.hardware.is_empty() {
            self.hardware.spawn(hardware_snapshot());
        }
    }

    pub(super) fn scan_devices(&mut self) {
        if self.devices.is_empty() {
            let audio = self.audio.clone();
            self.devices
                .spawn(async move { audio.devices().await.map_err(|error| error.to_string()) });
        }
    }

    pub(super) async fn refresh_devices(&mut self, publish: &impl Fn(Update)) {
        // The explicit refresh supersedes a background scan; a stale result must not overwrite it.
        self.devices.shutdown().await;
        let devices = match self.audio.devices().await {
            Ok(devices) => devices,
            Err(error) => {
                publish(Update::AdminError(error.to_string()));
                Vec::new()
            }
        };
        self.last_devices = Some(devices.clone());
        publish(Update::SpeechDevices(devices));
    }

    pub(super) async fn next(&mut self) -> Option<Update> {
        tokio::select! {
            result = self.hardware.join_next(), if !self.hardware.is_empty() => {
                result.and_then(Result::ok)
            }
            result = self.devices.join_next(), if !self.devices.is_empty() => {
                if let Some(Ok(Ok(devices))) = result && self.last_devices.as_ref() != Some(&devices) {
                    self.last_devices = Some(devices.clone());
                    Some(Update::SpeechDevices(devices))
                } else { None }
            }
            else => std::future::pending().await,
        }
    }
}
