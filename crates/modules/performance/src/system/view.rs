//! A section as blocks of rows, one block per device. Every struct is destructured in full and
//! each field is put in with [`Group::copied`] or [`Group::shown`], so a new field does not
//! compile until it is decided whether "Copy as text" includes it. Wrapping is the UI's job.
//!
//! A value that is missing has no row: its label is named in one line under the block.

mod devices;
mod machine;

use tt_core::perf::system::*;
use tt_core::perf::{Reading, Unavailable};

pub(super) use devices::{hertz, pixels, watt_hours};

pub const NO_PROBLEMS: &str = "No problems found.";
pub const NO_FAN_READING: &str = "Windows has no general way to read fan speed.";
/// Once per page, for every disk that is behind another maker's driver.
pub const VENDOR_DISK: &str = "Health, wear and temperature are not read: this disk uses a \
                               driver that is not from Microsoft.";

#[derive(Clone, PartialEq)]
pub struct Row {
    pub label: String,
    /// It may be a user-renamable name or an address: never log it.
    pub value: String,
    /// Whether "Copy as text" includes it.
    pub copied: bool,
    /// The used share of a volume, 0 to 1, drawn as a bar.
    pub used: Option<f32>,
}

/// The rows of one device, or of the section itself.
#[derive(Clone, Default, PartialEq)]
pub struct Group {
    /// A heading such as `Slot 2`; only where blocks have to be told apart.
    pub title: Option<String>,
    pub rows: Vec<Row>,
    /// Labels without a value on this PC, and whether they would have been copied.
    missing: Vec<(String, bool)>,
    /// A sentence of the block's own, and whether it is copied.
    pub note: Option<(String, bool)>,
}

impl Group {
    fn titled(title: Option<String>) -> Self {
        Self {
            title,
            ..Self::default()
        }
    }

    fn push(&mut self, label: impl Into<String>, value: Reading<String>, copied: bool) {
        match value {
            Ok(value) => self.rows.push(Row {
                label: label.into(),
                value,
                copied,
                used: None,
            }),
            // said once for the page, beside the button that changes it
            Err(Unavailable::DiskDriver) => {}
            Err(_) => self.missing.push((label.into(), copied)),
        }
    }

    fn copied(&mut self, label: impl Into<String>, value: Reading<String>) {
        self.push(label, value, true);
    }

    fn shown(&mut self, label: impl Into<String>, value: Reading<String>) {
        self.push(label, value, false);
    }

    /// The quiet line that names what has no value; `copied` limits it to the copied labels.
    pub fn missing_line(&self, copied: bool) -> Option<String> {
        let labels: Vec<&str> = self
            .missing
            .iter()
            .filter(|(_, is_copied)| !copied || *is_copied)
            .map(|(label, _)| label.as_str())
            .collect();
        (!labels.is_empty()).then(|| format!("Not reported: {}.", labels.join(", ")))
    }
}

/// A block holding one sentence and no rows.
fn note(text: &str, copied: bool) -> Group {
    Group {
        note: Some((text.to_owned(), copied)),
        ..Group::default()
    }
}

/// Battery is left out on a PC without one.
pub fn is_hidden(section: &Section) -> bool {
    matches!(section, Section::Battery(info) if info.batteries.is_empty())
}

/// Whether **Open Device Manager** belongs under the section.
pub fn offers_device_manager(section: &Section) -> bool {
    matches!(section, Section::ProblemDevices(info) if !info.devices.is_empty())
}

/// Whether a disk was left alone because of the setting `vendor_disk_queries`.
pub fn vendor_disk_blocked(section: &Section) -> bool {
    let refused = Err(Unavailable::DiskDriver);
    matches!(section, Section::Storage(info) if info.disks.iter().any(|disk| {
        disk.health == refused || disk.temperature_celsius == Err(Unavailable::DiskDriver)
    }))
}

pub fn groups(section: &Section) -> Vec<Group> {
    match section {
        Section::Windows(info) => vec![machine::windows(info)],
        Section::Processor(info) => vec![machine::processor(info)],
        Section::Motherboard(info) => machine::motherboard(info),
        Section::Memory(info) => machine::memory(info),
        Section::Graphics(GraphicsInfo { adapters }) => each(
            adapters,
            "Adapter",
            "No graphics adapters found.",
            devices::adapter,
        ),
        Section::Displays(DisplaysInfo { displays }) => devices::displays(displays),
        Section::Storage(StorageInfo { disks }) => {
            each(disks, "Disk", "No disks found.", devices::disk)
        }
        Section::Network(info) => devices::network(info),
        Section::Audio(info) => devices::audio(info),
        Section::Cameras(CamerasInfo { cameras }) => {
            each(cameras, "Camera", "No cameras found.", devices::camera)
        }
        Section::Bluetooth(info) => devices::bluetooth(info),
        Section::Battery(info) => devices::battery(info),
        Section::Cooling(info) => vec![devices::cooling(info)],
        Section::ProblemDevices(ProblemDevicesInfo { devices }) => {
            each(devices, "Device", NO_PROBLEMS, devices::problem)
        }
    }
}

/// One block per item, titled `<title> N` when there are several.
fn each<T>(items: &[T], title: &str, none: &str, fill: impl Fn(&T, &mut Group)) -> Vec<Group> {
    if items.is_empty() {
        return vec![note(none, true)];
    }
    let several = items.len() > 1;
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let mut group = Group::titled(several.then(|| format!("{title} {}", index + 1)));
            fill(item, &mut group);
            group
        })
        .collect()
}

fn on_off(on: bool) -> &'static str {
    if on { "On" } else { "Off" }
}

#[cfg(test)]
mod tests;
