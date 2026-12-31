//! Physical disks: activity from PDH, model and temperature from the storage stack.
//!
//! The device is opened with access 0. The serial number is never read out of the reply.

use std::collections::HashMap;

use tt_core::perf::{Demand, DeviceData, DeviceId, DeviceSample, DiskSample, Reading, Unavailable};
use windows::Win32::System::Ioctl::IOCTL_STORAGE_QUERY_PROPERTY;
use windows::Win32::System::Power::GetDevicePowerState;

use super::pdh::{Items, Query};
use super::slot::Slot;
use super::storage_driver::{self, Driver};
use super::{Detail, ioctl, wanted};
use crate::handle::{OwnedHandle, wide};

const IDLE: usize = 0;
const READ: usize = 1;
const WRITE: usize = 2;
/// Not a rate, so it names the disks from the first sample on.
const QUEUE: usize = 3;
const PATHS: [&str; 4] = [
    r"\PhysicalDisk(*)\% Idle Time",
    r"\PhysicalDisk(*)\Disk Read Bytes/sec",
    r"\PhysicalDisk(*)\Disk Write Bytes/sec",
    r"\PhysicalDisk(*)\Current Disk Queue Length",
];
const DEVICE_PROPERTY: u32 = 0;
const TEMPERATURE_PROPERTY: u32 = 52;

#[derive(Default)]
pub(super) struct Disks {
    query: Slot<Query>,
    /// By disk number; asked once per disk that appears.
    models: HashMap<u32, Reading<String>>,
    /// What runs each disk's controller, found once per disk. The setting is applied on
    /// every read, so that a change takes effect at once.
    drivers: HashMap<u32, Driver>,
}

impl Disks {
    pub(super) fn retry(&mut self) {
        self.query.retry();
    }

    /// Disks come and go with the instances of the wildcard query.
    pub(super) fn sample(&mut self, demand: &Demand, out: &mut Vec<DeviceSample>) {
        let Ok(query) = self
            .query
            .get_or_open("disk counters", || Query::open(&PATHS))
        else {
            return;
        };
        query.collect();
        let instances = query.instances(QUEUE);
        let mut disks: Vec<_> = instances.iter().filter_map(|i| disk(i)).collect();
        disks.sort();
        self.models
            .retain(|number, _| disks.iter().any(|d| d.0 == *number));
        self.drivers
            .retain(|number, _| disks.iter().any(|d| d.0 == *number));
        for (number, letters, instance) in disks {
            let Some(detail) = wanted(demand, DeviceId::Disk(number)) else {
                continue;
            };
            let model = if asks_model(demand, number) {
                self.models
                    .entry(number)
                    .or_insert_with(|| model(number))
                    .clone()
            } else {
                // Only the counters: the disk is not opened.
                Err(Unavailable::NotReported)
            };
            let rate = |counter| query.value(counter, &instance);
            let sample = DiskSample {
                model,
                active_percent: rate(IDLE).map(|idle| (100.0 - idle).clamp(0.0, 100.0) as f32),
                read_bytes_per_s: rate(READ),
                write_bytes_per_s: rate(WRITE),
                temperature: match detail {
                    Detail::Full => {
                        let driver = *self
                            .drivers
                            .entry(number)
                            .or_insert_with(|| storage_driver::of(number));
                        temperature(number, storage_driver::may_ask(driver, demand.vendor_disks))
                    }
                    Detail::Summary => Err(Unavailable::NotReported),
                },
            };
            let name = if letters.is_empty() {
                format!("Disk {number}")
            } else {
                format!("Disk {number} ({letters})")
            };
            out.push(DeviceSample {
                id: DeviceId::Disk(number),
                name,
                data: DeviceData::Disk(sample),
            });
        }
    }
}

/// The model comes from the disk itself, so only a device list or its details ask for it,
/// not `parts.disk`.
fn asks_model(demand: &Demand, number: u32) -> bool {
    demand.device_summaries || demand.device_details == Some(DeviceId::Disk(number))
}

/// Number, drive letters and the instance itself of names like `1 D: E:`; `_Total` is none.
fn disk(instance: &str) -> Option<(u32, String, String)> {
    let (number, letters) = instance.split_once(' ').unwrap_or((instance, ""));
    Some((
        number.parse().ok()?,
        letters.to_owned(),
        instance.to_owned(),
    ))
}

fn open(number: u32) -> Reading<OwnedHandle> {
    ioctl::open(&wide(&format!(r"\\.\PhysicalDrive{number}")), 0).map_err(|_| Unavailable::Failed)
}

fn property(device: &OwnedHandle, id: u32, reply: &mut [u8]) -> Option<usize> {
    // STORAGE_PROPERTY_QUERY: the property id and a standard query (0).
    let mut query = [0u8; 12];
    query[..4].copy_from_slice(&id.to_le_bytes());
    ioctl::control(device, IOCTL_STORAGE_QUERY_PROPERTY, &query, reply).ok()
}

fn model(number: u32) -> Reading<String> {
    let device = open(number)?;
    let mut reply = [0u8; 1024];
    let written = property(&device, DEVICE_PROPERTY, &mut reply);
    let model = written.and_then(|n| product(&reply[..n]));
    // It holds the serial number.
    crate::wipe::wipe(&mut reply);
    model.ok_or(Unavailable::NotReported)
}

/// The product id of a STORAGE_DEVICE_DESCRIPTOR.
fn product(descriptor: &[u8]) -> Option<String> {
    let offset = ioctl::u32_at(descriptor, 16)? as usize;
    if offset == 0 {
        return None;
    }
    let text = descriptor.get(offset..)?.split(|&b| b == 0).next()?;
    let text = String::from_utf8_lossy(text).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn temperature(number: u32, ask: Result<(), Unavailable>) -> Reading<f32> {
    ask?;
    let device = open(number)?;
    let mut on = windows::core::BOOL(1);
    // SAFETY: an open device handle and a valid out pointer.
    let known = unsafe { GetDevicePowerState(device.0, &mut on) }.as_bool();
    // Asking a powered-down disk could spin it up.
    if known && !on.as_bool() {
        return Err(Unavailable::NotReported);
    }
    let mut reply = [0u8; 512];
    let written = property(&device, TEMPERATURE_PROPERTY, &mut reply)
        .ok_or(Unavailable::NoDiskTemperature)?;
    celsius(&reply[..written])
}

/// The first sensor of a STORAGE_TEMPERATURE_DATA_DESCRIPTOR.
pub(crate) fn celsius(descriptor: &[u8]) -> Reading<f32> {
    let count = descriptor
        .get(12..14)
        .map(|b| u16::from_le_bytes([b[0], b[1]]));
    let value = descriptor
        .get(26..28)
        .map(|b| i16::from_le_bytes([b[0], b[1]]));
    match (count, value) {
        (Some(count), Some(value)) if count > 0 && (1..=125).contains(&value) => {
            Ok(f32::from(value))
        }
        _ => Err(Unavailable::NoDiskTemperature),
    }
}

impl Query {
    /// The instance names of a counter, valid or not.
    fn instances(&self, index: usize) -> Vec<String> {
        self.names(index).map_or_else(Vec::new, |items: &Items| {
            items.iter().map(|(name, _)| name.clone()).collect()
        })
    }
}

#[cfg(test)]
mod tests;
