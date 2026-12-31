//! String and number values under `HKEY_CURRENT_USER`.

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
    RegSetKeyValueW,
};
use windows::core::PCWSTR;

use crate::handle::wide;

/// `None` for a missing key or value.
fn found(status: WIN32_ERROR) -> windows::core::Result<Option<()>> {
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    status.ok().map(Some)
}

pub(crate) fn read_dword(subkey: &str, name: &str) -> windows::core::Result<Option<u32>> {
    let (subkey, name) = (wide(subkey), wide(name));
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: NUL-terminated names; the buffer is passed with its size.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    Ok(found(status)?.map(|()| value))
}

pub(crate) fn read_string(subkey: &str, name: &str) -> windows::core::Result<Option<String>> {
    let (subkey, name) = (wide(subkey), wide(name));
    let query = |buffer: Option<*mut core::ffi::c_void>, size: &mut u32| {
        // SAFETY: NUL-terminated names; `buffer`, if any, holds `size` bytes.
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                PCWSTR(name.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                buffer,
                Some(size),
            )
        }
    };
    let mut size = 0;
    if found(query(None, &mut size))?.is_none() {
        return Ok(None);
    }
    let mut units = vec![0u16; (size as usize).div_ceil(2)];
    if found(query(Some(units.as_mut_ptr().cast()), &mut size))?.is_none() {
        return Ok(None);
    }
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    Ok(Some(String::from_utf16_lossy(&units[..end])))
}

/// Creates the key if needed.
pub(crate) fn write_string(subkey: &str, name: &str, value: &str) -> windows::core::Result<()> {
    let (subkey, name, value) = (wide(subkey), wide(name), wide(value));
    // SAFETY: NUL-terminated strings; the size covers the terminator.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(name.as_ptr()),
            REG_SZ.0,
            Some(value.as_ptr().cast()),
            (value.len() * 2) as u32,
        )
    }
    .ok()
}

/// Removing a value that is not there succeeds.
pub(crate) fn delete_value(subkey: &str, name: &str) -> windows::core::Result<()> {
    let (subkey, name) = (wide(subkey), wide(name));
    // SAFETY: NUL-terminated names.
    let status = unsafe {
        RegDeleteKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(name.as_ptr()),
        )
    };
    found(status).map(drop)
}
