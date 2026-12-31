//! Physical disks through the storage stack, the device opened with access 0.
//!
//! The device descriptor holds the serial number: only the model and bus offsets are read
//! and the buffer is wiped. The geometry is asked for with room for the size alone. SATA and USB health would need admin rights and is not read.

mod parse;
mod volumes;

use tt_core::perf::system::{DiskKind, PhysicalDisk, StorageInfo, SystemError};
use tt_core::perf::{Reading, Unavailable};
use windows::Win32::System::Ioctl::{
    IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, IOCTL_STORAGE_QUERY_PROPERTY,
};
use windows::Win32::System::Power::GetDevicePowerState;

use self::parse::{Descriptor, HealthLog};
use crate::handle::{OwnedHandle, wide};
use crate::perf::{disk_celsius, ioctl, storage_driver};
use crate::wipe::wipe;

/// Disk numbers are small; gaps are left by removed disks.
const MAX_DISKS: u32 = 64;
const DEVICE_PROPERTY: u32 = 0;
const SEEK_PENALTY_PROPERTY: u32 = 7;
const TEMPERATURE_PROPERTY: u32 = 52;
/// `DISK_GEOMETRY_EX` up to the disk size. What would follow is the partition table's
/// signature or GUID, which a buffer of this length cannot receive.
const GEOMETRY_LEN: usize = 32;

pub(super) fn read(vendor_disks: bool) -> Result<StorageInfo, SystemError> {
    let letters = volumes::letters();
    let disks = (0..MAX_DISKS)
        .filter_map(|number| disk(number, vendor_disks, &letters))
        .collect();
    Ok(StorageInfo { disks })
}

/// `None` if there is no such disk, it is virtual, or it is a reader without a card.
fn disk(number: u32, vendor_disks: bool, letters: &[(char, u32)]) -> Option<PhysicalDisk> {
    let path = wide(&format!(r"\\.\PhysicalDrive{number}"));
    let device = ioctl::open(&path, 0).ok()?;
    let descriptor = descriptor(&device);
    if descriptor.as_ref().is_some_and(Descriptor::is_virtual) {
        return None;
    }
    // A sleeping disk is not asked for its size, temperature or health: those may need the
    // medium. The property queries are left to the storage driver.
    let awake = awake(&device);
    let size = if awake {
        size(&device)
    } else {
        Err(Unavailable::NotReported)
    };
    if awake && size.is_err() && descriptor.as_ref().is_some_and(|d| d.removable) {
        return None;
    }
    let bus = descriptor.as_ref().map_or(0, |d| d.bus);
    let ask = storage_driver::may_ask(storage_driver::of(number), vendor_disks);
    let health = health_wanted(ask, awake, bus)
        .and_then(|()| health_log(&device).ok_or(Unavailable::NotReported));
    let (model, firmware) = descriptor.map_or((None, None), |d| (d.model, d.firmware));
    Some(PhysicalDisk {
        model: model.ok_or(Unavailable::NotReported),
        firmware: firmware.ok_or(Unavailable::NotReported),
        // asking for the free space could spin up a disk that sleeps
        volumes: letters
            .iter()
            .filter(|&&(_, on)| on == number)
            .map(|&(letter, _)| volumes::volume(letter, awake))
            .collect(),
        size,
        kind: kind(&device, bus),
        bus: parse::bus_name(bus)
            .map(str::to_owned)
            .ok_or(Unavailable::NotReported),
        health: health.map(|h: HealthLog| h.health),
        wear_percent: health.map(|h| h.percent_used),
        temperature_celsius: temperature(&device, awake, ask),
    })
}

fn property(device: &OwnedHandle, id: u32, reply: &mut [u8]) -> Option<usize> {
    // STORAGE_PROPERTY_QUERY: the property id and a standard query (0).
    let mut query = [0u8; 12];
    query[..4].copy_from_slice(&id.to_le_bytes());
    ioctl::control(device, IOCTL_STORAGE_QUERY_PROPERTY, &query, reply).ok()
}

fn descriptor(device: &OwnedHandle) -> Option<Descriptor> {
    let mut reply = [0u8; 1024];
    let written = property(device, DEVICE_PROPERTY, &mut reply);
    let parsed = written.and_then(|n| parse::descriptor(&reply[..n]));
    // It holds the serial number.
    wipe(&mut reply);
    parsed
}

/// `false` only if Windows says the disk is powered down.
fn awake(device: &OwnedHandle) -> bool {
    let mut on = windows::core::BOOL(1);
    // SAFETY: an open device handle and a valid out pointer.
    let known = unsafe { GetDevicePowerState(device.0, &mut on) }.as_bool();
    !known || on.as_bool()
}

fn size(device: &OwnedHandle) -> Reading<u64> {
    let mut reply = [0u8; GEOMETRY_LEN];
    let written = ioctl::control(device, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], &mut reply)
        .map_err(|_| Unavailable::Failed)?;
    parse::disk_size(&reply[..written]).ok_or(Unavailable::NotReported)
}

fn kind(device: &OwnedHandle, bus: u32) -> Reading<DiskKind> {
    if bus == parse::BUS_NVME {
        return Ok(DiskKind::Ssd);
    }
    let mut reply = [0u8; 16];
    property(device, SEEK_PENALTY_PROPERTY, &mut reply)
        .and_then(|n| parse::seek_penalty(&reply[..n]))
        .ok_or(Unavailable::NotReported)
}

fn health_log(device: &OwnedHandle) -> Option<HealthLog> {
    let query = parse::health_query();
    let mut reply = [0u8; parse::HEALTH_QUERY_LEN];
    let written = ioctl::control(device, IOCTL_STORAGE_QUERY_PROPERTY, &query, &mut reply).ok()?;
    parse::health_log(&reply[..written])
}

/// Only an awake NVMe disk that may be asked is sent the health log query.
fn health_wanted(ask: Result<(), Unavailable>, awake: bool, bus: u32) -> Result<(), Unavailable> {
    ask?;
    (awake && bus == parse::BUS_NVME)
        .then_some(())
        .ok_or(Unavailable::NotReported)
}

fn temperature(device: &OwnedHandle, awake: bool, ask: Result<(), Unavailable>) -> Reading<f32> {
    ask?;
    if !awake {
        return Err(Unavailable::NotReported);
    }
    let mut reply = [0u8; 512];
    let written =
        property(device, TEMPERATURE_PROPERTY, &mut reply).ok_or(Unavailable::NoDiskTemperature)?;
    disk_celsius(&reply[..written])
}

#[cfg(test)]
mod tests;
