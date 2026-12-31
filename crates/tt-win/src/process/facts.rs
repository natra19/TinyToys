//! What rarely changes about a process. The caller caches it per identity.

use std::ffi::{OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use tt_core::perf::{Account, ProcessFacts, ProcessIdentity, Reading, Unavailable};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::{
    GetTokenInformation, IsWellKnownSid, PSID, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER,
    TokenElevation, TokenUser, WELL_KNOWN_SID_TYPE, WinLocalServiceSid, WinLocalSystemSid,
    WinNetworkServiceSid,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, IsProcessCritical, OpenProcessToken, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, PROCESS_TERMINATE,
    QueryFullProcessImageNameW,
};
use windows::core::{BOOL, PCWSTR, PWSTR};

use super::{ProcessError, open};
use crate::handle::{OwnedHandle, wide};

/// The longest path Windows gives, in UTF-16 units.
const MAX_PATH_UNITS: usize = 32_768;

/// `Err(Gone)` if the PID no longer belongs to this identity. A process that cannot be opened
/// at all has every field `Protected` and `critical` false.
pub fn facts(identity: ProcessIdentity) -> Result<ProcessFacts, ProcessError> {
    let process = match open::query(identity) {
        Ok(process) => process,
        Err(ProcessError::AccessDenied) => return Ok(unreadable()),
        Err(error) => return Err(error),
    };
    let path = image_path(process.0);
    let description = path.as_ref().ok().and_then(|path| description(path));
    let token = token(process.0);
    let access = access(identity);
    Ok(ProcessFacts {
        description,
        path,
        account: token
            .as_ref()
            .and_then(|t| account(t.0))
            .ok_or(Unavailable::Protected),
        elevated: token
            .as_ref()
            .and_then(|t| elevated(t.0))
            .ok_or(Unavailable::Protected),
        critical: is_critical(process.0).unwrap_or(false),
        access,
    })
}

fn unreadable() -> ProcessFacts {
    ProcessFacts {
        path: Err(Unavailable::Protected),
        description: None,
        account: Err(Unavailable::Protected),
        elevated: Err(Unavailable::Protected),
        critical: false,
        access: Err(Unavailable::Protected),
    }
}

/// Whether the rights to end and change it can be opened; the handle is closed at once.
/// The caller holds a handle, so the PID cannot have been reused.
fn access(identity: ProcessIdentity) -> Reading<()> {
    let rights = PROCESS_TERMINATE | PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION;
    match open::open_with(identity.pid, rights) {
        Ok(_) => Ok(()),
        Err(ProcessError::AccessDenied) => Err(Unavailable::Protected),
        Err(_) => Err(Unavailable::Failed),
    }
}

pub(super) fn is_critical(process: HANDLE) -> Result<bool, ProcessError> {
    let mut critical = BOOL::default();
    // SAFETY: the handle is open and `critical` is a valid out pointer.
    unsafe { IsProcessCritical(process, &mut critical) }?;
    Ok(critical.as_bool())
}

pub(super) fn image_path(process: HANDLE) -> Reading<PathBuf> {
    let mut buffer = vec![0u16; MAX_PATH_UNITS];
    let mut length = buffer.len() as u32;
    // SAFETY: the buffer is writable for `length` units.
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    }
    .map_err(|_| Unavailable::NotReported)?;
    Ok(PathBuf::from(OsString::from_wide(
        &buffer[..length as usize],
    )))
}

/// The `FileDescription` of the version info in the file's first language.
fn description(path: &Path) -> Option<String> {
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let path = PCWSTR(path.as_ptr());
    // SAFETY: `path` is NUL-terminated and outlives both calls; the block has the size asked.
    let block = unsafe {
        let size = GetFileVersionInfoSizeW(path, None);
        if size == 0 {
            return None;
        }
        // `u32` elements keep the block aligned for the records inside.
        let mut block = vec![0u32; (size as usize).div_ceil(4)];
        GetFileVersionInfoW(path, None, size, block.as_mut_ptr().cast()).ok()?;
        block
    };
    let translation = value(&block, r"\VarFileInfo\Translation", 1)?;
    let [language, codepage] = [*translation.first()?, *translation.get(1)?];
    let key = format!(r"\StringFileInfo\{language:04x}{codepage:04x}\FileDescription");
    let text = value(&block, &key, 2)?;
    let text = String::from_utf16_lossy(text);
    let text = text.trim_end_matches('\0').trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// A value of a version block as UTF-16 units. `unit_bytes` is the size of one unit of the
/// length the call reports: bytes (1) for binary values, characters (2) for strings.
fn value<'a>(block: &'a [u32], key: &str, unit_bytes: usize) -> Option<&'a [u16]> {
    let key = wide(key);
    let mut data: *mut c_void = std::ptr::null_mut();
    let mut length = 0u32;
    // SAFETY: `block` was filled by `GetFileVersionInfoW`; the key is NUL-terminated.
    let found = unsafe {
        VerQueryValueW(
            block.as_ptr().cast(),
            PCWSTR(key.as_ptr()),
            &mut data,
            &mut length,
        )
    };
    let bytes = length as usize * unit_bytes;
    let start = (data as usize).checked_sub(block.as_ptr() as usize)?;
    // A damaged file must not make us read outside the block.
    let inside = start.is_multiple_of(2) && start.checked_add(bytes)? <= size_of_val(block);
    if !found.as_bool() || !inside {
        return None;
    }
    // SAFETY: the range was just checked to lie inside `block` and to be aligned.
    Some(unsafe { std::slice::from_raw_parts(data.cast::<u16>(), bytes / 2) })
}

fn token(process: HANDLE) -> Option<OwnedHandle> {
    let mut token = HANDLE::default();
    // SAFETY: `token` is a valid out pointer.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.ok()?;
    Some(OwnedHandle(token))
}

fn elevated(token: HANDLE) -> Option<bool> {
    let mut elevation = TOKEN_ELEVATION::default();
    let mut length = 0;
    // SAFETY: the struct matches the class and size passed.
    unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of_val(&elevation) as u32,
            &mut length,
        )
    }
    .ok()?;
    Some(elevation.TokenIsElevated != 0)
}

/// A `TOKEN_USER` with the SID it points to.
struct User([u64; 16]);

impl User {
    fn of(token: HANDLE) -> Option<Self> {
        // `u64` elements give the alignment `TOKEN_USER` needs.
        let mut buffer = [0u64; 16];
        let mut length = 0;
        // SAFETY: the buffer is passed with its size in bytes.
        unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                Some(buffer.as_mut_ptr().cast()),
                size_of_val(&buffer) as u32,
                &mut length,
            )
        }
        .ok()?;
        Some(Self(buffer))
    }

    /// The bytes of the SID: revision, sub-authority count, authority, sub-authorities.
    fn sid(&self) -> Option<(PSID, &[u8])> {
        // SAFETY: `of` filled a TOKEN_USER whose SID lies in the same buffer. The buffer may
        // have moved since, so the SID is found by the fixed offset after the struct.
        unsafe {
            let base = self.0.as_ptr().cast::<u8>();
            let sid = base.add(size_of::<TOKEN_USER>());
            let length = 8 + 4 * usize::from(*sid.add(1));
            if size_of::<TOKEN_USER>() + length > size_of_val(&self.0) {
                return None;
            }
            let bytes = std::slice::from_raw_parts(sid, length);
            Some((PSID(sid.cast_mut().cast()), bytes))
        }
    }
}

fn own_sid() -> Option<&'static [u8]> {
    static OWN: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    OWN.get_or_init(|| {
        // SAFETY: the pseudo handle needs no closing.
        let token = token(unsafe { GetCurrentProcess() })?;
        User::of(token.0)?.sid().map(|(_, bytes)| bytes.to_vec())
    })
    .as_deref()
}

/// Only SIDs are compared; no account name is ever looked up.
fn account(token: HANDLE) -> Option<Account> {
    let user = User::of(token)?;
    let (sid, bytes) = user.sid()?;
    if Some(bytes) == own_sid() {
        return Some(Account::You);
    }
    let system: [WELL_KNOWN_SID_TYPE; 3] =
        [WinLocalSystemSid, WinLocalServiceSid, WinNetworkServiceSid];
    // SAFETY: `sid` points into `user`, which is alive.
    let is_system = system
        .iter()
        .any(|kind| unsafe { IsWellKnownSid(sid, *kind) }.as_bool());
    Some(if is_system {
        Account::System
    } else {
        Account::AnotherUser
    })
}
