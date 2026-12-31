//! Reading a shortcut without resolving it, and the exe behind a pinned item.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::{IShellItem2, IShellLinkW, SLGP_RAWPATH, ShellLink};
use windows::core::{Interface, PCWSTR};

use super::location::{self, Location};
use super::{Apartment, ShellTarget, shell_item, take_string};
use crate::lane::Lane;

const TIMEOUT: Duration = Duration::from_secs(3);
static LANE: Lane = Lane::new("qa-facts");

#[cfg(test)]
mod tests;

/// What a `.lnk` file stores. Empty fields are `None`.
#[derive(Default)]
pub(super) struct Link {
    pub(super) target: Option<PathBuf>,
    pub(super) icon: Option<PathBuf>,
}

/// Call on an apartment thread, for a local file.
pub(super) fn read(path: &Path) -> windows::core::Result<Link> {
    let file: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut target = [0u16; 1024];
    let mut icon = [0u16; 1024];
    let mut index = 0;
    // SAFETY: standard in-process activation; the name is NUL-terminated and the buffers are
    // passed with their lengths. `Resolve` is never called, so nothing searches for the target.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.cast::<IPersistFile>()?
            .Load(PCWSTR(file.as_ptr()), STGM_READ)?;
        // A link to a shell object has no path; that is not an error.
        let _ = link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32);
        let _ = link.GetIconLocation(&mut icon, &mut index);
    }
    Ok(Link {
        target: text_of(&target).map(expand),
        icon: text_of(&icon).map(expand),
    })
}

fn text_of(units: &[u16]) -> Option<String> {
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    (end > 0).then(|| String::from_utf16_lossy(&units[..end]))
}

/// Expands the `%VAR%` a raw shortcut path may start with.
fn expand(raw: String) -> PathBuf {
    let expanded = raw
        .strip_prefix('%')
        .and_then(|rest| rest.split_once('%'))
        .and_then(|(name, rest)| Some(format!("{}{rest}", std::env::var(name).ok()?)));
    PathBuf::from(expanded.unwrap_or(raw))
}

/// The `System.Link.TargetParsingPath` of a shell item, where it has one.
pub(super) fn item_target(target: &ShellTarget) -> Option<String> {
    let item = shell_item(target).ok()?.cast::<IShellItem2>().ok()?;
    // SAFETY: the key is a constant; the string is freed by `take_string`.
    let value = unsafe { item.GetString(&PKEY_Link_TargetParsingPath) }.ok()?;
    Some(take_string(value)).filter(|value| !value.is_empty())
}

/// The exe to match open windows against: a pinned `.exe`, the target of a pinned `.lnk`, or
/// the exe of a desktop app entry. Blocks for at most three seconds.
pub fn pinned_exe(target: &ShellTarget) -> Option<PathBuf> {
    match target {
        ShellTarget::Folder(_) => None,
        ShellTarget::File(path) if has_extension(path, "exe") => Some(path.clone()),
        ShellTarget::File(path) if !has_extension(path, "lnk") => None,
        _ => {
            let target = target.clone();
            LANE.run(TIMEOUT, move |_| exe_behind(&target))
                .ok()
                .flatten()
        }
    }
}

fn exe_behind(target: &ShellTarget) -> Option<PathBuf> {
    let _apartment = Apartment::enter().ok()?;
    let exe = match target {
        ShellTarget::File(path) if location::of(path) == Location::Local => {
            read(path).ok()?.target?
        }
        ShellTarget::App(id) => {
            let stored = item_target(target).map(PathBuf::from);
            stored.or_else(|| super::apps::path_in_id(id))?
        }
        _ => return None,
    };
    has_extension(&exe, "exe").then_some(exe)
}

pub(super) fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|found| found.eq_ignore_ascii_case(extension))
}
