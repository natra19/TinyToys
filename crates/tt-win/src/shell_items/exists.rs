//! Whether a pinned target is still there.

use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NOT_FOUND, ERROR_PATH_NOT_FOUND};

use super::location::{self, Location};
use super::{Apartment, ShellTarget, shell_item};
use crate::lane::Lane;

const TIMEOUT: Duration = Duration::from_secs(2);
static LANE: Lane = Lane::new("qa-exists");

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Present,
    Missing,
    /// A network path, or the question could not be answered. Not to be shown as missing.
    Unknown,
}

/// Blocks for at most two seconds.
pub fn check_exists(target: &ShellTarget) -> Presence {
    let target = target.clone();
    LANE.run(TIMEOUT, move |_| match &target {
        ShellTarget::App(_) => app_presence(&target),
        ShellTarget::File(path) => path_presence(path, false),
        ShellTarget::Folder(path) => path_presence(path, true),
    })
    .unwrap_or(Presence::Unknown)
}

fn path_presence(path: &Path, folder: bool) -> Presence {
    if location::of(path) != Location::Local {
        return Presence::Unknown;
    }
    match std::fs::metadata(path) {
        // a file where a folder was pinned, or the reverse, is not the pinned thing
        Ok(found) if found.is_dir() == folder => Presence::Present,
        Ok(_) => Presence::Missing,
        Err(error) if error.kind() == ErrorKind::NotFound => Presence::Missing,
        Err(_) => Presence::Unknown,
    }
}

fn app_presence(target: &ShellTarget) -> Presence {
    let Ok(_apartment) = Apartment::enter() else {
        return Presence::Unknown;
    };
    match shell_item(target) {
        Ok(_) => Presence::Present,
        Err(error) if is_not_found(&error) => Presence::Missing,
        Err(error) => {
            tracing::warn!(code = error.code().0, "could not look up an app");
            Presence::Unknown
        }
    }
}

fn is_not_found(error: &windows::core::Error) -> bool {
    [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_NOT_FOUND]
        .iter()
        .any(|code| error.code() == code.to_hresult())
}
