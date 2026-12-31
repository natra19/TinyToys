//! All processes through `NtQuerySystemInformation(SystemProcessInformation)`.
//!
//! The call is not a stable API, so the layout stays in this file: offsets are checked at
//! compile time and every snapshot is validated against what the documented calls say about
//! this process.

use std::ffi::c_void;
use std::mem::{offset_of, size_of};

use tt_core::perf::{ProcessIdentity, ProcessRecord};
use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};
use windows::Win32::Foundation::STATUS_INFO_LENGTH_MISMATCH;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId};

use super::{ProcessError, apps};

/// The fixed part of `SYSTEM_PROCESS_INFORMATION` on 64-bit Windows; the thread array follows.
#[repr(C)]
#[derive(Clone, Copy)]
struct Entry {
    next: u32,
    threads: u32,
    private_working_set: u64,
    hard_faults: u32,
    threads_high: u32,
    cycles: u64,
    created: u64,
    user: u64,
    kernel: u64,
    name_bytes: u16,
    name_capacity: u16,
    name: usize,
    base_priority: i32,
    pid: usize,
    parent: usize,
    handles: u32,
    session: u32,
    unique_key: usize,
    peak_virtual: usize,
    virtual_size: usize,
    page_faults: u32,
    peak_working_set: usize,
    working_set: usize,
    quota: [usize; 4],
    commit: usize,
    peak_commit: usize,
    private_bytes: usize,
    operations: [u64; 3],
    read: u64,
    write: u64,
    other: u64,
}

const _: () = {
    assert!(offset_of!(Entry, private_working_set) == 0x08);
    assert!(offset_of!(Entry, created) == 0x20);
    assert!(offset_of!(Entry, name_bytes) == 0x38);
    assert!(offset_of!(Entry, pid) == 0x50);
    assert!(offset_of!(Entry, handles) == 0x60);
    assert!(offset_of!(Entry, session) == 0x64);
    assert!(offset_of!(Entry, working_set) == 0x90);
    assert!(offset_of!(Entry, commit) == 0xB8);
    assert!(offset_of!(Entry, private_bytes) == 0xC8);
    assert!(offset_of!(Entry, read) == 0xE8);
    assert!(size_of::<Entry>() == 0x100);
};

const THREAD_ENTRY: usize = 0x50;
const FIRST_WORDS: usize = 1 << 17;
/// Room for processes that start between the size answer and the next try.
const HEADROOM: usize = 1 << 16;
const TRIES: u32 = 8;
const MAX_BYTES: usize = 64 << 20;

/// Takes snapshots, keeping its buffer between them.
#[derive(Debug, Default)]
pub struct Snapshot {
    buffer: Vec<u64>,
}

impl Snapshot {
    /// Every process except the idle process (PID 0), with `has_window` and
    /// `not_responding` filled in.
    pub fn take(&mut self) -> Result<Vec<ProcessRecord>, ProcessError> {
        let mut records = self.take_plain()?;
        let windows = apps::app_windows();
        for record in &mut records {
            record.has_window = windows.owners.contains(&record.identity.pid);
            record.not_responding = windows.hung.contains(&record.identity.pid);
        }
        Ok(records)
    }

    /// As `take`, without looking at any window.
    pub fn take_plain(&mut self) -> Result<Vec<ProcessRecord>, ProcessError> {
        let used = self.query()?;
        let mut records = parse(&self.buffer, used)?;
        validate(&records)?;
        records.retain(|record| record.identity.pid != 0);
        Ok(records)
    }

    /// Fills the buffer and returns the number of bytes written.
    fn query(&mut self) -> Result<usize, ProcessError> {
        if self.buffer.is_empty() {
            self.buffer.resize(FIRST_WORDS, 0);
        }
        for _ in 0..TRIES {
            let bytes = size_of_val(self.buffer.as_slice());
            let mut needed = 0u32;
            // SAFETY: the buffer is writable for `bytes` bytes and 8-byte aligned.
            let status = unsafe {
                NtQuerySystemInformation(
                    SystemProcessInformation,
                    self.buffer.as_mut_ptr().cast::<c_void>(),
                    bytes as u32,
                    &mut needed,
                )
            };
            if status == STATUS_INFO_LENGTH_MISMATCH {
                let wanted = (needed as usize).max(bytes) + HEADROOM;
                if wanted > MAX_BYTES {
                    return Err(ProcessError::Layout);
                }
                self.buffer.resize(wanted.div_ceil(8), 0);
                continue;
            }
            status.ok()?;
            let needed = needed as usize;
            return Ok(if needed == 0 {
                bytes
            } else {
                needed.min(bytes)
            });
        }
        Err(ProcessError::Layout)
    }
}

/// Walks the entries in the first `used` bytes. Nothing outside the buffer is read.
fn parse(buffer: &[u64], used: usize) -> Result<Vec<ProcessRecord>, ProcessError> {
    let used = used.min(size_of_val(buffer));
    let base = buffer.as_ptr().cast::<u8>();
    let mut records = Vec::new();
    let mut offset = 0usize;
    loop {
        if offset + size_of::<Entry>() > used {
            return Err(ProcessError::Layout);
        }
        // SAFETY: the whole header lies inside the buffer (checked above); every field is a
        // plain integer, so any bytes are a valid value.
        let entry = unsafe { base.add(offset).cast::<Entry>().read_unaligned() };
        records.push(record(buffer, used, &entry)?);
        if entry.next == 0 {
            return Ok(records);
        }
        let next = entry.next as usize;
        if next < size_of::<Entry>() + entry.threads as usize * THREAD_ENTRY {
            return Err(ProcessError::Layout);
        }
        offset += next;
    }
}

fn record(buffer: &[u64], used: usize, entry: &Entry) -> Result<ProcessRecord, ProcessError> {
    Ok(ProcessRecord {
        identity: ProcessIdentity {
            pid: entry.pid as u32,
            created: entry.created,
        },
        parent_pid: entry.parent as u32,
        session_id: entry.session,
        name: name(buffer, used, entry)?,
        cpu_ticks: entry.user.saturating_add(entry.kernel),
        private_working_set: entry.private_working_set,
        working_set: entry.working_set as u64,
        commit: entry.commit as u64,
        private_bytes: entry.private_bytes as u64,
        io_read_bytes: entry.read,
        io_write_bytes: entry.write,
        threads: entry.threads,
        handles: entry.handles,
        base_priority: entry.base_priority,
        has_window: false,
        not_responding: false,
    })
}

/// The image name points into the same buffer.
fn name(buffer: &[u64], used: usize, entry: &Entry) -> Result<String, ProcessError> {
    let length = usize::from(entry.name_bytes);
    if length == 0 {
        return Ok(String::new());
    }
    let start = entry
        .name
        .checked_sub(buffer.as_ptr() as usize)
        .filter(|start| {
            let end = start.checked_add(length);
            start.is_multiple_of(2) && end.is_some_and(|end| end <= used)
        })
        .ok_or(ProcessError::Layout)?;
    // SAFETY: a `u64` slice may be read as `u16`s: same memory, weaker alignment.
    let units = unsafe {
        std::slice::from_raw_parts(buffer.as_ptr().cast::<u16>(), size_of_val(buffer) / 2)
    };
    Ok(String::from_utf16_lossy(
        &units[start / 2..(start + length) / 2],
    ))
}

/// The entry of this process must agree with the documented calls.
fn validate(records: &[ProcessRecord]) -> Result<(), ProcessError> {
    // SAFETY: no preconditions; the pseudo handle needs no closing.
    let (pid, process) = unsafe { (GetCurrentProcessId(), GetCurrentProcess()) };
    let mut session = 0;
    // SAFETY: a valid out pointer.
    unsafe { ProcessIdToSessionId(pid, &mut session) }?;
    let created = crate::focus::creation_time(process).ok_or(ProcessError::Layout)?;
    let own = records
        .iter()
        .find(|record| record.identity.pid == pid)
        .ok_or(ProcessError::Layout)?;
    let agrees = own.identity.created == created
        && own.session_id == session
        && own.private_working_set <= own.working_set;
    if agrees {
        Ok(())
    } else {
        Err(ProcessError::Layout)
    }
}

#[cfg(test)]
mod tests;
