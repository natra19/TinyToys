//! What the sampler has to read for what the window shows, and the one-slot hand-over.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tt_core::perf::{Demand, DeviceId};
use tt_core::settings::{PerformanceTab, UpdateSeconds};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowState {
    #[default]
    Closed,
    Minimized,
    Open,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewState {
    pub window: WindowState,
    pub paused: bool,
    pub tab: PerformanceTab,
    pub selected: DeviceId,
    /// The setting `firmware_thermal_zones`.
    pub firmware_zones: bool,
    /// The setting `vendor_disk_queries`.
    pub vendor_disks: bool,
}

/// Nothing while the window is closed, minimized or paused.
pub fn demand_for(view: ViewState) -> Demand {
    if view.window != WindowState::Open || view.paused {
        return Demand::default();
    }
    match view.tab {
        PerformanceTab::Processes => Demand {
            processes: true,
            ..Demand::default()
        },
        PerformanceTab::Performance => Demand {
            device_summaries: true,
            device_details: Some(view.selected),
            firmware_zones: view.firmware_zones && view.selected == DeviceId::Cpu,
            vendor_disks: view.vendor_disks && matches!(view.selected, DeviceId::Disk(_)),
            ..Demand::default()
        },
        // read once, by the loader
        PerformanceTab::System => Demand::default(),
        PerformanceTab::Connections => Demand {
            connections: true,
            ..Demand::default()
        },
    }
}

pub fn interval(seconds: UpdateSeconds) -> Duration {
    Duration::from_secs(u64::from(u8::from(seconds)))
}

/// Holds at most one pending snapshot; a newer one replaces it.
#[derive(Debug)]
pub struct Mailbox<T>(Mutex<Option<T>>);

impl<T> Default for Mailbox<T> {
    fn default() -> Self {
        Self(Mutex::new(None))
    }
}

impl<T> Mailbox<T> {
    /// Returns whether the receiver has to be woken: `false` when it already has a wake-up
    /// pending.
    pub fn put(&self, value: T) -> bool {
        self.slot().replace(value).is_none()
    }

    pub fn take(&self) -> Option<T> {
        self.slot().take()
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Option<T>> {
        // The slot is whole even if a holder panicked.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;
