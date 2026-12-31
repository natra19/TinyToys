//! The bytes of a day file: a header, then frames of `length, CRC-32, payload`. A payload is a
//! name or a record. Names are numbered by their order in the file, so a record refers to a
//! name by a small number. Integers are little-endian; counts and sizes are LEB128.
//!
//! The file is not trusted: nothing here allocates by a length read from it.

use std::collections::HashMap;
use std::sync::Arc;

use super::{ProcessUse, Record, Totals};

const MAGIC: [u8; 4] = *b"TTPH";
const VERSION: u16 = 1;
pub(crate) const HEADER_LEN: usize = 8;
const FRAME_HEAD_LEN: usize = 8;
const MAX_PAYLOAD: usize = 2048;
/// A Windows file name is at most 255 UTF-16 units.
const MAX_NAME_BYTES: usize = 1024;
/// More than the ten a record can have.
const MAX_PROCESSES: usize = 16;
/// The year 10000.
const TIME_LIMIT_MS: i64 = 253_402_300_800_000;

const TAG_NAME: u8 = 1;
const TAG_RECORD: u8 = 2;

pub(crate) fn header() -> [u8; HEADER_LEN] {
    let mut header = [0; HEADER_LEN];
    header[..4].copy_from_slice(&MAGIC);
    header[4..6].copy_from_slice(&VERSION.to_le_bytes());
    header
}

/// Whether a record can be stored at all.
pub(crate) fn storable_time(time_ms: i64) -> bool {
    (0..TIME_LIMIT_MS).contains(&time_ms)
}

/// The last path component, cut to the longest name stored: a path never reaches the file.
pub(crate) fn image_name(name: &str) -> &str {
    let name = name.rsplit(['\\', '/']).next().unwrap_or_default();
    let mut end = name.len().min(MAX_NAME_BYTES);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    &name[..end]
}

/// The names a file has defined so far.
#[derive(Default)]
pub(crate) struct NameTable {
    names: Vec<Arc<str>>,
    ids: HashMap<Arc<str>, u16>,
}

impl NameTable {
    fn push(&mut self, name: Arc<str>) -> Option<u16> {
        let id = u16::try_from(self.names.len()).ok()?;
        self.ids.insert(name.clone(), id);
        self.names.push(name);
        Some(id)
    }
}

/// Appends the frames of `record`, preceded by those of names the file does not have yet.
pub(crate) fn encode_record(out: &mut Vec<u8>, record: &Record, names: &mut NameTable) {
    let mut entries = Vec::new();
    let mut count = 0u8;
    for process in record.processes.iter().take(MAX_PROCESSES) {
        let name = image_name(&process.name);
        if name.is_empty() {
            continue;
        }
        let known = names.ids.get(name).copied();
        let id = known.or_else(|| {
            let id = names.push(name.into())?;
            let mut payload = vec![TAG_NAME];
            payload.extend_from_slice(name.as_bytes());
            push_frame(out, &payload);
            Some(id)
        });
        // A file with 65,536 names takes no new ones.
        let Some(id) = id else { continue };
        push_process(&mut entries, id, process);
        count += 1;
    }

    let mut payload = vec![TAG_RECORD];
    payload.extend_from_slice(&record.time_ms.to_le_bytes());
    push_totals(&mut payload, &record.totals);
    payload.push(count);
    payload.extend_from_slice(&entries);
    push_frame(out, &payload);
}

fn push_frame(out: &mut Vec<u8>, payload: &[u8]) {
    // Bounded by MAX_NAME_BYTES and MAX_PROCESSES, far below u32::MAX.
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&crc32fast::hash(payload).to_le_bytes());
    out.extend_from_slice(payload);
}

/// Hundredths of a percent.
fn percent(value: Option<f32>) -> Option<u16> {
    value
        .filter(|value| value.is_finite())
        .map(|value| (value.clamp(0.0, 100.0) * 100.0).round() as u16)
}

fn push_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

/// A mask of the values that are there, then those values.
fn push_totals(out: &mut Vec<u8>, totals: &Totals) {
    let percents = [
        percent(totals.cpu_percent),
        percent(totals.disk_active_percent),
        percent(totals.gpu_percent),
    ];
    let numbers = [
        totals.memory_used_mb.map(u64::from),
        totals.memory_total_mb.map(u64::from),
        totals.disk_read_bytes_per_s,
        totals.disk_write_bytes_per_s,
        totals.receive_bytes_per_s,
        totals.send_bytes_per_s,
    ];
    let present = percents
        .iter()
        .map(Option::is_some)
        .chain(numbers.iter().map(Option::is_some));
    let mask = present
        .enumerate()
        .fold(0u16, |mask, (bit, there)| mask | u16::from(there) << bit);
    out.extend_from_slice(&mask.to_le_bytes());
    for value in percents.into_iter().flatten() {
        out.extend_from_slice(&value.to_le_bytes());
    }
    for value in numbers.into_iter().flatten() {
        push_varint(out, value);
    }
}

fn push_process(out: &mut Vec<u8>, id: u16, process: &ProcessUse) {
    let cpu = percent(process.cpu_percent);
    push_varint(out, u64::from(id));
    out.push(u8::from(cpu.is_some()) | u8::from(process.memory_mb.is_some()) << 1);
    if let Some(cpu) = cpu {
        out.extend_from_slice(&cpu.to_le_bytes());
    }
    if let Some(memory) = process.memory_mb {
        push_varint(out, u64::from(memory));
    }
    push_varint(out, u64::from(process.count));
}

/// How the readable part of a file ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    Clean,
    /// The last write did not finish.
    Torn,
    /// A frame is damaged; what follows it is lost.
    Corrupt,
    /// Not a history file of this version. It must not be changed.
    Foreign,
}

pub(crate) struct Scan {
    /// In the order they were written.
    pub(crate) records: Vec<Record>,
    pub(crate) names: NameTable,
    /// Bytes up to the end of the last good frame; a writer cuts the file back to here.
    pub(crate) good_len: usize,
    pub(crate) end: End,
}

/// Reads until the first bad or short frame.
pub(crate) fn scan(bytes: &[u8]) -> Scan {
    let mut scan = Scan {
        records: Vec::new(),
        names: NameTable::default(),
        good_len: 0,
        end: End::Clean,
    };
    let zeros = |rest: &[u8]| rest.iter().all(|byte| *byte == 0);
    let expected = header();
    // A power cut can leave a new file short or filled with zeros.
    if zeros(bytes) || (bytes.len() < HEADER_LEN && expected.starts_with(bytes)) {
        if !bytes.is_empty() {
            scan.end = End::Torn;
        }
        return scan;
    }
    if bytes.len() < HEADER_LEN || bytes[..6] != expected[..6] {
        scan.end = End::Foreign;
        return scan;
    }
    scan.good_len = HEADER_LEN;
    while scan.good_len < bytes.len() {
        let rest = &bytes[scan.good_len..];
        match frame(rest) {
            Ok(payload) if apply(payload, &mut scan).is_some() => {
                scan.good_len += FRAME_HEAD_LEN + payload.len();
            }
            Err(End::Torn) => {
                scan.end = End::Torn;
                break;
            }
            _ => {
                scan.end = if zeros(rest) { End::Torn } else { End::Corrupt };
                break;
            }
        }
    }
    scan
}

/// The payload of the frame at the start of `bytes`.
fn frame(bytes: &[u8]) -> Result<&[u8], End> {
    let mut reader = Reader(bytes);
    let length = reader.u32().ok_or(End::Torn)? as usize;
    let crc = reader.u32().ok_or(End::Torn)?;
    if length == 0 || length > MAX_PAYLOAD {
        return Err(End::Corrupt);
    }
    let payload = reader.take(length).ok_or(End::Torn)?;
    if crc32fast::hash(payload) != crc {
        return Err(End::Corrupt);
    }
    Ok(payload)
}

/// `None` when the payload makes no sense.
fn apply(payload: &[u8], scan: &mut Scan) -> Option<()> {
    let mut reader = Reader(payload);
    match reader.u8()? {
        TAG_NAME => {
            let name = std::str::from_utf8(reader.0).ok()?;
            if name.is_empty() || image_name(name) != name {
                return None;
            }
            scan.names.push(name.into())?;
        }
        TAG_RECORD => {
            let record = read_record(&mut reader, &scan.names)?;
            if !reader.0.is_empty() {
                return None;
            }
            scan.records.push(record);
        }
        _ => return None,
    }
    Some(())
}

fn read_record(reader: &mut Reader<'_>, names: &NameTable) -> Option<Record> {
    let time_ms = i64::from_le_bytes(reader.array()?);
    if !storable_time(time_ms) {
        return None;
    }
    let totals = read_totals(reader)?;
    let count = usize::from(reader.u8()?);
    if count > MAX_PROCESSES {
        return None;
    }
    let mut processes = Vec::with_capacity(count);
    for _ in 0..count {
        let id = usize::try_from(reader.varint()?).ok()?;
        let name = names.names.get(id)?.clone();
        let flags = reader.u8()?;
        if flags > 3 {
            return None;
        }
        processes.push(ProcessUse {
            name,
            cpu_percent: reader.optional(flags & 1 != 0, Reader::percent)?,
            memory_mb: reader.optional(flags & 2 != 0, Reader::small)?,
            count: reader.small()?,
        });
    }
    Some(Record {
        time_ms,
        totals,
        processes,
    })
}

fn read_totals(reader: &mut Reader<'_>) -> Option<Totals> {
    let mask = u16::from_le_bytes(reader.array()?);
    if mask >= 1 << 9 {
        return None;
    }
    let has = |bit: u16| mask & 1 << bit != 0;
    // The order of `push_totals`: the percentages, then the numbers.
    Some(Totals {
        cpu_percent: reader.optional(has(0), Reader::percent)?,
        disk_active_percent: reader.optional(has(1), Reader::percent)?,
        gpu_percent: reader.optional(has(2), Reader::percent)?,
        memory_used_mb: reader.optional(has(3), Reader::small)?,
        memory_total_mb: reader.optional(has(4), Reader::small)?,
        disk_read_bytes_per_s: reader.optional(has(5), Reader::varint)?,
        disk_write_bytes_per_s: reader.optional(has(6), Reader::varint)?,
        receive_bytes_per_s: reader.optional(has(7), Reader::varint)?,
        send_bytes_per_s: reader.optional(has(8), Reader::varint)?,
    })
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(taken)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn u8(&mut self) -> Option<u8> {
        self.array::<1>().map(|[byte]| byte)
    }

    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn percent(&mut self) -> Option<f32> {
        let hundredths = u16::from_le_bytes(self.array()?);
        (hundredths <= 10_000).then(|| f32::from(hundredths) / 100.0)
    }

    fn varint(&mut self) -> Option<u64> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let byte = self.u8()?;
            value |= u64::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                return Some(value);
            }
        }
        None
    }

    fn small(&mut self) -> Option<u32> {
        u32::try_from(self.varint()?).ok()
    }

    /// The outer `None` is damage, the inner one a value that was not stored.
    fn optional<T>(
        &mut self,
        there: bool,
        read: impl FnOnce(&mut Self) -> Option<T>,
    ) -> Option<Option<T>> {
        if there {
            read(self).map(Some)
        } else {
            Some(None)
        }
    }
}

#[cfg(test)]
mod tests;
