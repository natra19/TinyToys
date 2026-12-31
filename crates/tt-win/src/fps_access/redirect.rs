//! Looks for per-user registry keys that would change what an elevated launch starts.
//! `HKCU\Software\Classes` overrides the machine's file associations without any rights.

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
use windows::Win32::System::Registry::{HKEY, KEY_QUERY_VALUE, RegCloseKey, RegOpenKeyExW};
use windows::core::{PCWSTR, w};

/// The `runas` verb of programs (its `command` lies below it) and the class of `.exe`.
const OVERRIDES: [PCWSTR; 2] = [
    w!(r"Software\Classes\exefile\shell\runas"),
    w!(r"Software\Classes\.exe"),
];

/// `root` is `HKEY_CURRENT_USER`, or a test's own key. A key that cannot be looked at
/// counts as present.
pub(super) fn is_present(root: HKEY) -> bool {
    OVERRIDES.iter().any(|&subkey| {
        let mut key = HKEY::default();
        // SAFETY: a static NUL-terminated name and a valid out pointer.
        let status = unsafe { RegOpenKeyExW(root, subkey, None, KEY_QUERY_VALUE, &mut key) };
        if status.is_ok() {
            // SAFETY: opened just above, closed once.
            let _ = unsafe { RegCloseKey(key) };
        }
        status != ERROR_FILE_NOT_FOUND && status != ERROR_PATH_NOT_FOUND
    })
}
