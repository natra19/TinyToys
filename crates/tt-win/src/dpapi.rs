//! Encryption for the current Windows user (DPAPI).
//!
//! Protects against other accounts and copied files, not against programs running as this user.

use std::io;

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};

use crate::wipe::wipe;

/// Encrypts `plain` for the current user. Never shows a prompt.
pub fn protect(plain: &[u8]) -> io::Result<Vec<u8>> {
    let input = blob(plain)?;
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `input` points into `plain`, which outlives the call and is only read; `output`
    // is a valid out pointer; the optional pointers are absent.
    unsafe {
        CryptProtectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    }
    .map_err(io::Error::other)?;
    Ok(take(output, false))
}

/// The reverse of [`protect`]; fails for another user's data or changed bytes.
pub fn unprotect(protected: &[u8]) -> io::Result<Vec<u8>> {
    let input = blob(protected)?;
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as in `protect`.
    unsafe {
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    }
    .map_err(io::Error::other)?;
    Ok(take(output, true))
}

fn blob(bytes: &[u8]) -> io::Result<CRYPT_INTEGER_BLOB> {
    Ok(CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).map_err(|_| io::ErrorKind::InvalidInput)?,
        pbData: bytes.as_ptr().cast_mut(),
    })
}

/// Copies and frees what DPAPI allocated; `secret` clears it first.
fn take(output: CRYPT_INTEGER_BLOB, secret: bool) -> Vec<u8> {
    if output.pbData.is_null() {
        return Vec::new();
    }
    // SAFETY: a successful call returns `cbData` bytes at `pbData`, owned by the caller and
    // not referenced elsewhere.
    let bytes = unsafe { std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize) };
    let copy = bytes.to_vec();
    if secret {
        wipe(bytes);
    }
    // SAFETY: allocated by DPAPI with LocalAlloc, freed once, and `bytes` is not used again.
    unsafe { LocalFree(Some(HLOCAL(output.pbData.cast()))) };
    copy
}

#[cfg(test)]
mod tests;
