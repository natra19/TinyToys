//! The monitor of a recording and the recorded part of its frames.

use tt_core::capture::Point;

use crate::grab::{self, GrabError};
use crate::monitors;
use crate::record::video::{RecordError, Settings};

/// Where the recorded part is.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Plan {
    pub(crate) region_origin: Point,
    /// The region's corner within the monitor's frames.
    pub(crate) origin: Point,
    pub(crate) frame: (u32, u32),
}

impl Plan {
    pub(super) fn new(settings: &Settings, monitor: tt_core::capture::Rect) -> Self {
        Self {
            region_origin: settings.region.origin,
            origin: Point {
                x: (settings.region.left() - monitor.left()) as i32,
                y: (settings.region.top() - monitor.top()) as i32,
            },
            frame: (monitor.width, monitor.height),
        }
    }
}

/// The bounds of the monitor that holds the whole region.
pub(super) fn monitor_of(settings: &Settings) -> Result<tt_core::capture::Rect, RecordError> {
    let _dpi = grab::DpiAware::enter();
    monitors::displays()
        .map_err(|_| GrabError::NoMonitor)?
        .iter()
        .map(|d| crate::frozen::pixels::to_core(d.monitor.bounds))
        .find(|bounds| bounds.intersect(settings.region) == Some(settings.region))
        .ok_or(RecordError::OneScreen)
}
