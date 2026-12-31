//! The replies of the storage IOCTLs.

use tt_core::perf::system::{DiskHealth, DiskKind};

use crate::perf::ioctl::u32_at;

pub(super) const BUS_NVME: u32 = 17;
/// STORAGE_PROPERTY_QUERY header, STORAGE_PROTOCOL_SPECIFIC_DATA and the 512-byte log page.
pub(super) const HEALTH_QUERY_LEN: usize = 8 + PROTOCOL_DATA_LEN + LOG_LEN;
const PROTOCOL_DATA_LEN: usize = 40;
const LOG_LEN: usize = 512;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Descriptor {
    pub(super) model: Option<String>,
    /// The product revision, which is the firmware version.
    pub(super) firmware: Option<String>,
    pub(super) bus: u32,
    pub(super) removable: bool,
}

impl Descriptor {
    /// `BusTypeVirtual` and `BusTypeFileBackedVirtual`: not a physical disk.
    pub(super) fn is_virtual(&self) -> bool {
        matches!(self.bus, 14 | 15)
    }
}

/// From a STORAGE_DEVICE_DESCRIPTOR: the product id, revision, bus type and removable flag
/// only.
pub(super) fn descriptor(bytes: &[u8]) -> Option<Descriptor> {
    let bus = u32_at(bytes, 28)?;
    let removable = *bytes.get(10)? != 0;
    let model = text_at(bytes, u32_at(bytes, 16)? as usize);
    let firmware = text_at(bytes, u32_at(bytes, 20)? as usize);
    Some(Descriptor {
        model,
        firmware,
        bus,
        removable,
    })
}

fn text_at(bytes: &[u8], offset: usize) -> Option<String> {
    (offset >= 36)
        .then(|| bytes.get(offset..))
        .flatten()
        // Without its NUL the text could run into the next field.
        .and_then(|rest| rest.iter().position(|&b| b == 0).map(|end| &rest[..end]))
        .map(|text| String::from_utf8_lossy(text).trim().to_owned())
        .filter(|text| !text.is_empty())
}

pub(super) fn bus_name(bus: u32) -> Option<&'static str> {
    Some(match bus {
        1 => "SCSI",
        2 => "ATAPI",
        3 => "ATA",
        4 => "IEEE 1394",
        5 => "SSA",
        6 => "Fibre Channel",
        7 => "USB",
        8 => "RAID",
        9 => "iSCSI",
        10 => "SAS",
        11 => "SATA",
        12 => "SD",
        13 => "MMC",
        16 => "Storage Spaces",
        BUS_NVME => "NVMe",
        18 => "SCM",
        19 => "UFS",
        _ => return None,
    })
}

/// `DiskSize` of a DISK_GEOMETRY_EX; `None` for no medium.
pub(super) fn disk_size(bytes: &[u8]) -> Option<u64> {
    let size = u64::from_le_bytes(bytes.get(24..32)?.try_into().ok()?);
    (size != 0 && size <= i64::MAX as u64).then_some(size)
}

/// `IncursSeekPenalty` of a DEVICE_SEEK_PENALTY_DESCRIPTOR.
pub(super) fn seek_penalty(bytes: &[u8]) -> Option<DiskKind> {
    Some(match bytes.get(8)? {
        0 => DiskKind::Ssd,
        _ => DiskKind::Hdd,
    })
}

/// Asks the NVMe driver for log page 2, SMART / health information.
pub(super) fn health_query() -> [u8; HEALTH_QUERY_LEN] {
    let words: [u32; 8] = [
        50, // StorageDeviceProtocolSpecificProperty
        0,  // PropertyStandardQuery
        3,  // ProtocolTypeNvme
        2,  // NVMeDataTypeLogPage
        2,  // the health log
        0,  // sub value
        PROTOCOL_DATA_LEN as u32,
        LOG_LEN as u32,
    ];
    let mut query = [0u8; HEALTH_QUERY_LEN];
    for (chunk, word) in query.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        *chunk = word.to_le_bytes();
    }
    query
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HealthLog {
    pub(super) health: DiskHealth,
    pub(super) percent_used: u8,
}

/// From a STORAGE_PROTOCOL_DATA_DESCRIPTOR that carries the health log.
pub(super) fn health_log(reply: &[u8]) -> Option<HealthLog> {
    // The protocol data starts at 8; its offset and length are relative to it.
    let offset = u32_at(reply, 8 + 16)? as usize;
    let length = u32_at(reply, 8 + 20)? as usize;
    if offset < PROTOCOL_DATA_LEN || length < 6 {
        return None;
    }
    let log = reply.get(offset.checked_add(8)?..)?.get(..6)?;
    // A composite temperature of 0 kelvin means the page was not filled in.
    if log[1] == 0 && log[2] == 0 {
        return None;
    }
    // Critical warning bits: 2 reliability degraded, 3 read-only.
    let health = match log[0] {
        0 => DiskHealth::Healthy,
        warning if warning & 0b1100 != 0 => DiskHealth::Unhealthy,
        _ => DiskHealth::Warning,
    };
    Some(HealthLog {
        health,
        percent_used: log[5],
    })
}
