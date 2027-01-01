//! What Quick Access needs from the Windows shell: installed
//! apps, icons, existence, launching, known folders and a few desktop facts.
//!
//! Every query except [`launch`] blocks: call it on a worker, never on the UI thread. A query
//! that reaches a shell extension runs on a throwaway apartment thread and is waited for only
//! a bounded time ([`crate::lane`]); while a stuck one is out, its kind is refused at once.
//! Nothing here logs a name, a path or an app id.

use std::path::PathBuf;

use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName};
use windows::core::{PCWSTR, PWSTR};

mod apps;
mod desktop;
mod exists;
mod folders;
pub(crate) mod icons;
mod launch;
mod links;
mod location;
mod start;
mod thumbnail;

pub use apps::{App, installed_apps};
pub use desktop::animations_enabled;
pub use exists::{Presence, check_exists};
pub use folders::known_folder;
pub use icons::{Generic, Icon, IconImage, load_icon};
pub use launch::{LaunchFailure, launch};
pub use links::pinned_exe;
pub use start::{StartError, display_name, export_start_layout};
pub use thumbnail::{load_thumbnail, media_duration};

/// Something the shell can show and open.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ShellTarget {
    /// An `shell:AppsFolder` id.
    App(String),
    /// An absolute path, known-folder variables already expanded.
    File(PathBuf),
    Folder(PathBuf),
}

impl ShellTarget {
    /// The name the shell parses.
    fn parsing_name(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;

        match self {
            Self::App(id) => crate::handle::wide(&format!(r"shell:AppsFolder\{id}")),
            Self::File(path) | Self::Folder(path) => {
                path.as_os_str().encode_wide().chain([0]).collect()
            }
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ShellError {
    #[error("a shell call failed: {0}")]
    Windows(#[from] crate::OsError),
    #[error("the shell did not answer in time")]
    Timeout,
    #[error("the shell is still busy with an earlier call")]
    Busy,
}

impl From<crate::lane::Stall> for ShellError {
    fn from(stall: crate::lane::Stall) -> Self {
        match stall {
            crate::lane::Stall::Busy => Self::Busy,
            crate::lane::Stall::Timeout => Self::Timeout,
        }
    }
}

/// A single-threaded apartment for this thread, left when dropped.
struct Apartment;

impl Apartment {
    fn enter() -> windows::core::Result<Self> {
        // SAFETY: balanced by CoUninitialize in `drop`, on the same thread: the guard is
        // not Send-relevant as it never leaves the function that made it.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok()?;
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: `enter` initialised COM on this thread.
        unsafe { CoUninitialize() };
    }
}

fn shell_item(target: &ShellTarget) -> windows::core::Result<IShellItem> {
    let name = target.parsing_name();
    // SAFETY: the name is NUL-terminated and outlives the call.
    unsafe { SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None) }
}

/// Copies and frees a string the shell allocated.
fn take_string(text: PWSTR) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: a non-null string from the shell is NUL-terminated and not freed yet.
    let copy = String::from_utf16_lossy(unsafe { text.as_wide() });
    // SAFETY: allocated by the shell for the caller to free, and not used again.
    unsafe { CoTaskMemFree(Some(text.0.cast_const().cast())) };
    copy
}
