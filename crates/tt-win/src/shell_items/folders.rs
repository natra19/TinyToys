//! The known folders behind the `%VAR%` prefixes of stored paths.

use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_Profile, FOLDERID_ProgramData, FOLDERID_ProgramFiles,
    FOLDERID_ProgramFilesX86, FOLDERID_Public, FOLDERID_RoamingAppData, FOLDERID_Windows,
    KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath,
};
use windows::core::GUID;

use super::take_string;

#[cfg(test)]
mod tests;

/// The folder of one of the names in `tt_core::quick_access::KNOWN_FOLDERS`, ignoring case.
/// Reads no disk, so it may be called anywhere.
pub fn known_folder(name: &str) -> Option<String> {
    let id = [
        ("LOCALAPPDATA", FOLDERID_LocalAppData),
        ("APPDATA", FOLDERID_RoamingAppData),
        ("USERPROFILE", FOLDERID_Profile),
        ("PUBLIC", FOLDERID_Public),
        ("ProgramData", FOLDERID_ProgramData),
        ("ProgramFiles(x86)", FOLDERID_ProgramFilesX86),
        ("ProgramFiles", FOLDERID_ProgramFiles),
        ("SystemRoot", FOLDERID_Windows),
    ]
    .into_iter()
    .find(|(known, _)| known.eq_ignore_ascii_case(name))?
    .1;
    folder_path(&id)
}

pub(super) fn folder_path(id: &GUID) -> Option<String> {
    // SAFETY: `id` is a valid GUID; the returned string is freed by `take_string`.
    let path = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None) }.ok()?;
    Some(take_string(path)).filter(|path| !path.is_empty())
}
