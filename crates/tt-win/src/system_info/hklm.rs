//! Named values under `HKEY_LOCAL_MACHINE`. Only the value asked for is read, never a whole key.

use tt_core::perf::{Reading, Unavailable};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, REG_ROUTINE_FLAGS, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    RegGetValueW,
};
use windows::core::PCWSTR;

use crate::handle::wide;

/// Larger than any value read here; an EDID with extensions is under 32 KiB.
const LIMIT: u32 = 64 * 1024;

fn bytes(subkey: &str, name: &str, kind: REG_ROUTINE_FLAGS) -> Reading<Vec<u8>> {
    let (subkey, name) = (wide(subkey), wide(name));
    let query = |buffer: Option<*mut core::ffi::c_void>, size: &mut u32| {
        // SAFETY: NUL-terminated names; `buffer`, if any, holds `size` bytes.
        unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(subkey.as_ptr()),
                PCWSTR(name.as_ptr()),
                kind,
                None,
                buffer,
                Some(size),
            )
        }
    };
    let mut size = 0;
    let status = query(None, &mut size);
    if status == ERROR_FILE_NOT_FOUND || size > LIMIT {
        return Err(Unavailable::NotReported);
    }
    if status != ERROR_SUCCESS {
        return Err(Unavailable::Failed);
    }
    let mut buffer = vec![0u8; size as usize];
    if query(Some(buffer.as_mut_ptr().cast()), &mut size) != ERROR_SUCCESS {
        return Err(Unavailable::Failed);
    }
    buffer.truncate(size as usize);
    Ok(buffer)
}

/// Trimmed; an empty string counts as missing.
pub(super) fn string(subkey: &str, name: &str) -> Reading<String> {
    let raw = bytes(subkey, name, RRF_RT_REG_SZ)?;
    let units: Vec<u16> = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .take_while(|&u| u != 0)
        .collect();
    let text = String::from_utf16_lossy(&units).trim().to_owned();
    if text.is_empty() {
        Err(Unavailable::NotReported)
    } else {
        Ok(text)
    }
}

pub(super) fn dword(subkey: &str, name: &str) -> Reading<u32> {
    let raw = bytes(subkey, name, RRF_RT_REG_DWORD)?;
    raw.try_into()
        .map(u32::from_le_bytes)
        .map_err(|_| Unavailable::Failed)
}

/// The caller zeroes the result where it holds identifiers.
pub(super) fn binary(subkey: &str, name: &str) -> Reading<Vec<u8>> {
    bytes(subkey, name, RRF_RT_REG_BINARY)
}
