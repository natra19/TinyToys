//! Keeps the selected device valid while devices come and go.

use tt_core::perf::DeviceId;

/// The device to show: the selected one, or the processor when it disappeared.
pub fn reconcile(selected: DeviceId, listed: &[DeviceId]) -> DeviceId {
    if listed.contains(&selected) {
        selected
    } else {
        DeviceId::Cpu
    }
}

/// The device `step` places from `selected` (Up is -1, Down is 1), stopping at the ends.
pub fn neighbour(selected: DeviceId, listed: &[DeviceId], step: isize) -> DeviceId {
    let Some(at) = listed.iter().position(|id| *id == selected) else {
        return DeviceId::Cpu;
    };
    let last = listed.len() - 1;
    listed[at.saturating_add_signed(step).min(last)]
}

#[cfg(test)]
mod tests;
