//! Projection of microphone observations and their independently invalidated visual region.
use neuromita::audio::monitor::MonitorSnapshot;
use rune::{LiveRev, Tracked};
use std::sync::{
    Arc,
    atomic::{AtomicU16, Ordering},
};

#[derive(Clone, Default)]
pub(crate) struct MeterSignal {
    sample: Arc<AtomicU16>,
    revision: LiveRev,
}

impl MeterSignal {
    fn publish(&self, level: u8, peak: u8) {
        let next = u16::from_le_bytes([level, peak]);
        if self.sample.swap(next, Ordering::AcqRel) != next {
            self.revision.bump();
        }
    }

    pub(crate) fn sample(&self) -> [u8; 2] {
        self.sample.load(Ordering::Acquire).to_le_bytes()
    }

    pub(crate) fn revision(&self) -> &LiveRev {
        &self.revision
    }
}

#[derive(Default, PartialEq, Eq)]
pub(crate) struct MonitorStatus {
    pub running: bool,
    pub device: String,
    pub error: Option<String>,
}

#[derive(Default)]
pub(crate) struct MonitorUi {
    pub status: Tracked<MonitorStatus>,
    pub meter: MeterSignal,
    pub(crate) region: rune::RetainedRegion,
}

impl MonitorUi {
    /// Applies a Core observation; returns true only for fields read by the view.
    pub(crate) fn observe(&mut self, snapshot: MonitorSnapshot) -> bool {
        let MonitorSnapshot {
            running,
            level,
            peak,
            device,
            error,
        } = snapshot;
        self.meter.publish(level, peak);
        Tracked::set(
            &mut self.status,
            MonitorStatus {
                running,
                device,
                error,
            },
        )
    }
}
