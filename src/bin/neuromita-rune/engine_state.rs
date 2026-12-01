//! AI Engine observes the existing desktop owners; only UI request state lives here.
use super::state::{Connection, State};
use crate::desktop_common::runtime::Command;
use neuromita::presentation::hardware::HardwareView;

#[derive(Default)]
pub(super) enum Maintenance {
    #[default]
    Idle,
    Confirm,
    Running,
    Finished(Result<usize, String>),
}

#[derive(Default)]
pub(super) struct EngineUi {
    pub hardware: Option<HardwareView>,
    pub refreshing: bool,
    pub hardware_error: Option<String>,
    pub runtime_observed: bool,
    pub maintenance: Maintenance,
}
impl EngineUi {
    pub fn observe_hardware(&mut self, snapshot: HardwareView) {
        self.hardware = Some(snapshot);
        self.refreshing = false;
        self.hardware_error = None;
    }
    pub fn close_confirmation(&mut self) {
        if matches!(self.maintenance, Maintenance::Confirm) {
            self.maintenance = Maintenance::Idle;
        }
    }
    pub fn interrupted(&mut self, error: &str) {
        if self.refreshing {
            self.hardware_error = Some(error.into());
        }
        self.refreshing = false;
        self.runtime_observed = false;
        if matches!(self.maintenance, Maintenance::Running) {
            self.maintenance = Maintenance::Finished(Err(error.into()));
        }
        self.close_confirmation();
    }
}
impl State {
    pub fn engine_live(&self) -> bool {
        !self.preview && matches!(self.connection, Connection::Connected(_))
    }
    pub fn engine_refresh(&mut self) {
        if !self.engine_live() || self.engine_ui.refreshing || self.engine_ui.hardware.is_none() {
            return;
        }
        self.engine_ui.hardware_error = None;
        if self.dispatch(Command::RefreshHardware) {
            self.engine_ui.refreshing = true;
        } else {
            self.engine_ui.hardware_error = self.error.take();
        }
    }
    pub fn engine_can_clean(&self) -> bool {
        self.engine_live()
            && !self.hub.busy()
            && !matches!(self.engine_ui.maintenance, Maintenance::Running)
    }
    pub fn engine_review_cleanup(&mut self) {
        if self.engine_can_clean() {
            self.engine_ui.maintenance = Maintenance::Confirm;
        }
    }
    pub fn engine_cleanup(&mut self) {
        if !self.engine_can_clean() || !matches!(self.engine_ui.maintenance, Maintenance::Confirm) {
            return;
        }
        self.engine_ui.maintenance = if self.dispatch(Command::CleanupNativeRuntime) {
            Maintenance::Running
        } else {
            Maintenance::Finished(Err(self.error.take().unwrap_or_default()))
        };
    }
}

pub(super) fn preview_hardware() -> HardwareView {
    use neuromita::{
        ai_runtime::system_hardware::{CudaDevice, SystemAdapter, SystemHardware},
        presentation::hardware::HardwarePresenter,
    };
    HardwarePresenter::present(SystemHardware {
        adapters: vec![SystemAdapter {
            name: "NVIDIA GeForce RTX 4060 (Preview)".into(),
            vendor_id: 0x10de,
            device_id: 0,
            dedicated_memory_bytes: 8 * 1024 * 1024 * 1024,
            luid: [0; 8],
            pci_address: None,
            cuda: Some(CudaDevice {
                ordinal: 0,
                major: 8,
                minor: 9,
            }),
        }],
        errors: Vec::new(),
    })
}
