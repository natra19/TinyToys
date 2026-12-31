//! The installed apps, read from `shell:AppsFolder`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows::Win32::Storage::EnhancedStorage::{PKEY_Link_Arguments, PKEY_Link_TargetParsingPath};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItem2,
    KF_FLAG_DONT_VERIFY, SHGetKnownFolderItem, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};
use windows::core::{GUID, Interface};

use super::links::has_extension;
use super::{Apartment, ShellError, folders, take_string};
use crate::lane::{Cancel, Lane};

const TIMEOUT: Duration = Duration::from_secs(15);
/// Far above any real Start menu; stops an enumerator that never ends.
const MAX_ENTRIES: usize = 5000;
static LANE: Lane = Lane::new("qa-apps");

mod filter;
#[cfg(test)]
mod tests;

/// One entry of the Start menu's app list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub name: String,
    /// The id to store and to launch with.
    pub app_id: String,
    /// The exe of a desktop app, where Windows says which it is.
    pub exe: Option<PathBuf>,
}

/// The apps without web links, uninstallers and help entries, sorted by name. Blocks for at
/// most fifteen seconds.
pub fn installed_apps() -> Result<Vec<App>, ShellError> {
    let started = Instant::now();
    let apps = LANE.run(TIMEOUT, read_apps)??;
    tracing::debug!(
        count = apps.len(),
        ms = started.elapsed().as_millis() as u64,
        "read the installed apps"
    );
    Ok(apps)
}

fn read_apps(cancel: &Cancel) -> Result<Vec<App>, ShellError> {
    let _apartment = Apartment::enter()?;
    // SAFETY: the folder id is a constant; the enumerator is bound from a live item.
    let entries: IEnumShellItems = unsafe {
        let folder: IShellItem =
            SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DONT_VERIFY, None)?;
        folder.BindToHandler(None, &BHID_EnumItems)?
    };
    let mut apps = Vec::new();
    for _ in 0..MAX_ENTRIES {
        if cancel.is_cancelled() {
            break;
        }
        let mut next = [None];
        let mut fetched = 0;
        // SAFETY: the slice has room for the one item asked for.
        unsafe { entries.Next(&mut next, Some(&mut fetched)) }?;
        let Some(item) = next[0].take() else {
            break;
        };
        apps.extend(describe(&item));
    }
    apps.sort_by_cached_key(|app: &App| (app.name.to_lowercase(), app.app_id.clone()));
    apps.dedup_by(|a, b| a.app_id == b.app_id);
    Ok(apps)
}

/// `None` for an entry that is filtered out or cannot be read.
fn describe(item: &IShellItem) -> Option<App> {
    // SAFETY: plain getters on a live item; `take_string` frees the results.
    let (name, app_id) = unsafe {
        let name = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        let name = take_string(name);
        let id = item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).ok()?;
        (name, take_string(id))
    };
    if name.is_empty() || app_id.is_empty() {
        return None;
    }
    let properties = item.cast::<IShellItem2>().ok();
    let property = |key| {
        // SAFETY: the key is a constant; the string is freed by `take_string`.
        let value = unsafe { properties.as_ref()?.GetString(key) }.ok()?;
        Some(take_string(value)).filter(|value| !value.is_empty())
    };
    let target = property(&PKEY_Link_TargetParsingPath)
        .map(PathBuf::from)
        .or_else(|| path_in_id(&app_id));
    let arguments = property(&PKEY_Link_Arguments);
    let entry = filter::Entry {
        name: &name,
        app_id: &app_id,
        target: target.as_deref().and_then(|path| path.to_str()),
        arguments: arguments.as_deref(),
    };
    if !filter::is_app(&entry) {
        return None;
    }
    let exe = target.filter(|path| has_extension(path, "exe"));
    Some(App { name, app_id, exe })
}

/// The path an id spells out: `{known folder GUID}\rest`, which Windows gives to desktop apps
/// without an id of their own.
pub(super) fn path_in_id(app_id: &str) -> Option<PathBuf> {
    let (guid, rest) = app_id.strip_prefix('{')?.split_once("}\\")?;
    let hex: String = guid.chars().filter(|c| *c != '-').collect();
    if guid.len() != 36 || hex.len() != 32 {
        return None;
    }
    let id = GUID::from_u128(u128::from_str_radix(&hex, 16).ok()?);
    Some(PathBuf::from(folders::folder_path(&id)?).join(rest))
}
