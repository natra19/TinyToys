//! The memory structures (types 16 and 17) of the raw SMBIOS table.
//!
//! The table also holds serial numbers, asset tags and the system UUID. Only the fields below are
//! looked at; nothing here keeps, returns or formats the buffer. Every access is bounds-checked,
//! as the table is whatever the firmware vendor wrote.

use tt_core::perf::system::MemorySlot;
use tt_core::perf::{Reading, Unavailable};

/// `RawSMBIOSData`: four version bytes and the length of the table.
const HEADER: usize = 8;
const ARRAY: u8 = 16;
const DEVICE: u8 = 17;
const END: u8 = 127;
const SYSTEM_MEMORY: u8 = 3;
/// More slots than any board declares; a larger number is taken as noise.
const MOST_SLOTS: usize = 256;
const MIB: u64 = 1024 * 1024;

pub(super) struct Slots {
    pub(super) filled: Vec<MemorySlot>,
    pub(super) free: u32,
}

struct Structure<'a> {
    kind: u8,
    /// The formatted area, header included.
    data: &'a [u8],
    /// The strings, each ending in NUL.
    strings: &'a [u8],
}

impl Structure<'_> {
    fn byte(&self, at: usize) -> Option<u8> {
        self.data.get(at).copied()
    }

    fn word(&self, at: usize) -> Option<u16> {
        Some(u16::from_le_bytes(
            self.data.get(at..at + 2)?.try_into().ok()?,
        ))
    }

    fn dword(&self, at: usize) -> Option<u32> {
        Some(u32::from_le_bytes(
            self.data.get(at..at + 4)?.try_into().ok()?,
        ))
    }

    /// The string whose 1-based number is at `at`.
    fn string(&self, at: usize) -> Reading<String> {
        let number = self.byte(at).filter(|&n| n > 0);
        let bytes = number
            .and_then(|n| self.strings.split(|&b| b == 0).nth(usize::from(n) - 1))
            .ok_or(Unavailable::NotReported)?;
        meaningful(&String::from_utf8_lossy(bytes))
    }
}

/// Trimmed text, without the placeholders firmware vendors leave in.
pub(super) fn meaningful(text: &str) -> Reading<String> {
    const PLACEHOLDERS: [&str; 10] = [
        "unknown",
        "not specified",
        "to be filled by o.e.m.",
        "default string",
        "undefined",
        "none",
        "system manufacturer",
        "system product name",
        "system version",
        "not applicable",
    ];
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    let text = text.trim();
    if text.is_empty() || PLACEHOLDERS.iter().any(|p| text.eq_ignore_ascii_case(p)) {
        Err(Unavailable::NotReported)
    } else {
        Ok(text.to_owned())
    }
}

/// Stops at the end marker, at a structure shorter than its header and at a cut one.
fn structures(mut table: &[u8]) -> impl Iterator<Item = Structure<'_>> {
    std::iter::from_fn(move || {
        let length = usize::from(*table.get(1)?);
        let kind = table[0];
        if length < 4 || kind == END {
            return None;
        }
        let data = table.get(..length)?;
        let rest = &table[length..];
        let end = rest.windows(2).position(|pair| pair == [0, 0])?;
        table = &rest[end + 2..];
        Some(Structure {
            kind,
            data,
            strings: &rest[..end],
        })
    })
}

/// Megabytes, or kilobytes with the top bit set; `0x7FFF` defers to the extended field.
fn size(device: &Structure) -> Reading<u64> {
    match device.word(0x0C) {
        None | Some(0xFFFF) => Err(Unavailable::NotReported),
        Some(0x7FFF) => device
            .dword(0x1C)
            .map(|mb| u64::from(mb & 0x7FFF_FFFF) * MIB)
            .filter(|&bytes| bytes > 0)
            .ok_or(Unavailable::NotReported),
        Some(value) if value & 0x8000 != 0 => Ok(u64::from(value & 0x7FFF) * 1024),
        Some(value) => Ok(u64::from(value) * MIB),
    }
}

fn mts(device: &Structure, short: usize, extended: usize) -> Option<u32> {
    match device.word(short)? {
        0 => None,
        0xFFFF => device.dword(extended).filter(|&v| v > 0),
        value => Some(u32::from(value)),
    }
}

/// The configured speed where given, else the rated one.
fn speed(device: &Structure) -> Reading<u32> {
    mts(device, 0x20, 0x58)
        .or_else(|| mts(device, 0x15, 0x54))
        .ok_or(Unavailable::NotReported)
}

fn form_factor(device: &Structure) -> Reading<String> {
    let name = match device.byte(0x0E) {
        Some(0x05) => "Chip",
        Some(0x09) => "DIMM",
        Some(0x0B) => "Soldered chips",
        Some(0x0C) => "RIMM",
        Some(0x0D) => "SODIMM",
        Some(0x0F) => "FB-DIMM",
        _ => return Err(Unavailable::NotReported),
    };
    Ok(name.to_owned())
}

fn kind(device: &Structure) -> Reading<String> {
    let name = match device.byte(0x12) {
        Some(0x0F) => "SDRAM",
        Some(0x12) => "DDR",
        Some(0x13) => "DDR2",
        Some(0x18) => "DDR3",
        Some(0x1A) => "DDR4",
        Some(0x1B) => "LPDDR",
        Some(0x1C) => "LPDDR2",
        Some(0x1D) => "LPDDR3",
        Some(0x1E) => "LPDDR4",
        Some(0x22) => "DDR5",
        Some(0x23) => "LPDDR5",
        _ => return Err(Unavailable::NotReported),
    };
    Ok(name.to_owned())
}

/// The slots of the system memory arrays, from the buffer `GetSystemFirmwareTable` fills.
/// `None` if it describes none.
pub(super) fn slots(raw: &[u8]) -> Option<Slots> {
    let length = u32::from_le_bytes(raw.get(4..HEADER)?.try_into().ok()?) as usize;
    let body = raw.get(HEADER..)?;
    let table = &body[..length.min(body.len())];
    // Handle and declared slot count of each system memory array.
    let arrays: Vec<(u16, u16)> = structures(table)
        .filter(|s| s.kind == ARRAY && s.byte(0x05) == Some(SYSTEM_MEMORY))
        .filter_map(|s| Some((s.word(0x02)?, s.word(0x0D)?)))
        .collect();
    let mut filled = Vec::new();
    let mut records = 0usize;
    for device in structures(table).filter(|s| s.kind == DEVICE) {
        let ours = arrays.is_empty()
            || device
                .word(0x04)
                .is_some_and(|h| arrays.iter().any(|&(a, _)| a == h));
        if !ours || records == MOST_SLOTS {
            continue;
        }
        records += 1;
        if device.word(0x0C).is_none_or(|size| size == 0) {
            continue;
        }
        filled.push(MemorySlot {
            size: size(&device),
            kind: kind(&device),
            speed_mts: speed(&device),
            rated_mts: mts(&device, 0x15, 0x54).ok_or(Unavailable::NotReported),
            maker: device.string(0x17),
            // the part number, not the serial number at 0x18
            part_number: device.string(0x1A),
            form_factor: form_factor(&device),
        });
    }
    let declared: usize = arrays.iter().map(|&(_, n)| usize::from(n)).sum();
    let slots = if declared <= MOST_SLOTS {
        records.max(declared)
    } else {
        records
    };
    (records > 0).then(|| Slots {
        free: (slots - filled.len()) as u32,
        filled,
    })
}

#[cfg(test)]
mod tests;
