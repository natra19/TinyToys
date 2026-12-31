//! The user's Pictures, Videos and Documents, wherever they were moved to (OneDrive included),
//! and the folder captures are saved in.

use std::path::{Path, PathBuf};

use tt_core::paths::Environment;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_Documents, FOLDERID_Pictures, FOLDERID_Videos, KF_FLAG_DONT_VERIFY,
    SHGetKnownFolderPath,
};

/// The folder under Pictures or Videos.
const APP_FOLDER: &str = "TinyToys";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserFolder {
    Pictures,
    Videos,
    Documents,
}

impl UserFolder {
    fn name(self) -> &'static str {
        match self {
            Self::Pictures => "Pictures",
            Self::Videos => "Videos",
            Self::Documents => "Documents",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureFolder {
    /// `screenshots_folder`
    Screenshots,
    /// `recordings_folder`
    Recordings,
}

#[derive(Debug, thiserror::Error)]
pub enum FolderError {
    #[error("Windows doesn't know this folder")]
    Unknown,
    /// The setting is not a full path, so it would depend on the current folder.
    #[error("the folder in the settings is not a full path")]
    Relative,
}

/// Where Windows says the folder is. It may not exist yet, or be offline; reads no disk.
pub fn user_folder(folder: UserFolder) -> Result<PathBuf, FolderError> {
    let id = match folder {
        UserFolder::Pictures => FOLDERID_Pictures,
        UserFolder::Videos => FOLDERID_Videos,
        UserFolder::Documents => FOLDERID_Documents,
    };
    // SAFETY: `id` is a valid GUID and no token is passed.
    let path = unsafe { SHGetKnownFolderPath(&id, KF_FLAG_DONT_VERIFY, None) }
        .map_err(|_| FolderError::Unknown)?;
    // SAFETY: on success a NUL-terminated string.
    let text = unsafe { path.to_string() };
    // SAFETY: allocated by the shell for the caller to free, and not used again.
    unsafe { CoTaskMemFree(Some(path.0.cast_const().cast())) };
    match text {
        Ok(text) if !text.is_empty() => Ok(text.into()),
        _ => Err(FolderError::Unknown),
    }
}

/// The folder to save in: the `setting` if not empty, else under `TINYTOYS_DATA_DIR` when that
/// is set (`<dir>\Pictures`, `<dir>\Videos`), else `TinyToys` in the user's Pictures or Videos.
/// Nothing is created; [`crate::png_file::save_new`] makes it on first use.
pub fn capture_folder(
    kind: CaptureFolder,
    setting: &str,
    environment: &Environment,
) -> Result<PathBuf, FolderError> {
    resolve(kind, setting, environment, user_folder)
}

fn resolve(
    kind: CaptureFolder,
    setting: &str,
    environment: &Environment,
    known: impl FnOnce(UserFolder) -> Result<PathBuf, FolderError>,
) -> Result<PathBuf, FolderError> {
    if !setting.is_empty() {
        let path = Path::new(setting);
        return path
            .is_absolute()
            .then(|| path.to_path_buf())
            .ok_or(FolderError::Relative);
    }
    let base = match kind {
        CaptureFolder::Screenshots => UserFolder::Pictures,
        CaptureFolder::Recordings => UserFolder::Videos,
    };
    // As `AppPaths`: an empty variable counts as unset.
    match environment.data_dir.as_ref().filter(|dir| !dir.is_empty()) {
        Some(dir) => Ok(Path::new(dir).join(base.name())),
        None => Ok(known(base)?.join(APP_FOLDER)),
    }
}

#[cfg(test)]
mod tests;
