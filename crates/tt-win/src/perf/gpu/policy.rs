//! Which GPU may be asked for vendor values. Pure: the power state, the displays and the
//! vendor are passed in.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use tt_core::perf::{Reading, Unavailable};

/// A GPU that had engine load this recently is in use anyway.
const RECENT_LOAD: Duration = Duration::from_secs(10);

/// What identifies an adapter to the drivers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) devnode: u32,
    /// Without it no vendor is asked.
    pub(crate) luid: Option<u64>,
    pub(super) nvidia: bool,
    /// An NVIDIA driver with which NVML is not loaded.
    pub(super) no_nvml: bool,
    /// PCI bus (segment in the upper bits) and device.
    pub(super) pci: Option<(u32, u32)>,
}

impl Target {
    /// The LUID, or a stand-in that no LUID takes.
    pub(super) fn id(self) -> u64 {
        self.luid.unwrap_or(u64::MAX - u64::from(self.devnode))
    }
}

/// The values only a driver can give.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Values {
    pub(super) temperature: Reading<f32>,
    pub(super) power_watts: Reading<f32>,
    pub(super) clock_mhz: Reading<u32>,
    pub(super) fan_percent: Reading<f32>,
}

impl Values {
    pub(super) fn missing(reason: Unavailable) -> Self {
        Self {
            temperature: Err(reason),
            power_watts: Err(reason),
            clock_mhz: Err(reason),
            fan_percent: Err(reason),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Access {
    /// Not in D0: nothing is queried.
    Asleep,
    /// Awake and asked about, but unused: left alone so that it can sleep.
    Idle,
    /// Not to be queried: not the one asked about, unreadable, or without a LUID.
    Closed,
    Query,
}

pub(super) trait PowerSource {
    /// `None` if the state cannot be read.
    fn in_d0(&mut self, devnode: u32) -> Option<bool>;
}

pub(super) trait Vendor {
    /// `nvml` is false while any NVIDIA adapter may be asleep or has a bad driver.
    fn query(&mut self, target: &Target, nvml: bool) -> Values;
    fn shut_down_nvml(&mut self);
    /// Another reader still asks for values between these polls: keep NVML loaded.
    fn held(&self) -> bool {
        false
    }
}

/// When each adapter last showed engine load.
#[derive(Default)]
pub(super) struct Activity(HashMap<u64, Instant>);

impl Activity {
    pub(super) fn note(&mut self, loaded: &HashSet<u64>, now: Instant) {
        self.0.extend(loaded.iter().map(|&luid| (luid, now)));
    }

    fn recent(&self, luid: u64, now: Instant) -> bool {
        self.0
            .get(&luid)
            .is_some_and(|&at| now.saturating_duration_since(at) <= RECENT_LOAD)
    }
}

/// `chosen`: the adapter is one whose driver values are asked for.
fn gate(
    in_d0: Option<bool>,
    has_luid: bool,
    chosen: bool,
    in_use: impl FnOnce() -> bool,
) -> Access {
    match in_d0 {
        Some(false) => Access::Asleep,
        Some(true) if chosen && has_luid => {
            if in_use() {
                Access::Query
            } else {
                Access::Idle
            }
        }
        Some(true) | None => Access::Closed,
    }
}

/// Reads every adapter's power state and asks the vendor only about `asked`, and only
/// if it is in D0 and drives a display or was loaded lately.
pub(super) fn poll(
    targets: &[Target],
    asked: &[u64],
    power: &mut dyn PowerSource,
    displays: &mut dyn FnMut() -> HashSet<u64>,
    activity: &Activity,
    now: Instant,
    vendor: &mut dyn Vendor,
) -> Vec<(Access, Values)> {
    let states: Vec<_> = targets.iter().map(|t| power.in_d0(t.devnode)).collect();
    let nvml = targets
        .iter()
        .zip(&states)
        .all(|(t, &state)| !t.nvidia || (state == Some(true) && !t.no_nvml));
    let mut used_nvml = false;
    let out = targets
        .iter()
        .zip(states)
        .map(|(target, state)| {
            let chosen = asked.contains(&target.id());
            let access = gate(state, target.luid.is_some(), chosen, || {
                target
                    .luid
                    .is_some_and(|l| activity.recent(l, now) || displays().contains(&l))
            });
            let values = match access {
                Access::Query => {
                    used_nvml |= nvml && target.nvidia;
                    vendor.query(target, nvml)
                }
                Access::Asleep => Values::missing(Unavailable::Asleep),
                Access::Idle => Values::missing(Unavailable::Idle),
                Access::Closed => Values::missing(Unavailable::NotReported),
            };
            (access, values)
        })
        .collect();
    // nothing was asked this time, and no NVIDIA adapter may be asleep
    let keep = asked.is_empty() && nvml && vendor.held();
    if !used_nvml && !keep {
        vendor.shut_down_nvml();
    }
    out
}

#[cfg(test)]
mod tests;
