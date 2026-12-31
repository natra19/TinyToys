//! Which of the top-level windows are listed, and how an app is told apart and named.

use std::collections::HashMap;
use std::path::PathBuf;

#[cfg(test)]
mod tests;

const CORE_WINDOW_CLASS: &str = "Windows.UI.Core.CoreWindow";
/// Owner chains are short; the bound only guards against a cycle.
const MAX_OWNERS: usize = 16;
const SEPARATORS: [&str; 3] = [" - ", " \u{2013} ", " \u{2014} "];

/// What was read about one top-level window. Holds titles and paths: never log it.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct RawWindow {
    pub window: isize,
    pub pid: u32,
    pub title: String,
    pub class: String,
    /// The direct owner, 0 when unowned.
    pub owner: isize,
    /// `GetLastActivePopup`; the window itself or 0 when it has none.
    pub last_active_popup: isize,
    pub visible: bool,
    pub cloaked: bool,
    pub tool_window: bool,
    pub app_window: bool,
    pub no_activate: bool,
    pub topmost: bool,
    /// Has the `ITaskList_Deleted` property.
    pub task_list_deleted: bool,
    pub minimized: bool,
    /// False when the window lies entirely outside every monitor.
    pub on_screen: bool,
    /// The monitor handle, 0 when on none.
    pub monitor: isize,
    pub elevated: bool,
    pub hung: bool,
    /// AppUserModelID set on the window.
    pub window_app_id: Option<String>,
    /// AppUserModelID of the process (of the hosted app for a Store app).
    pub process_app_id: Option<String>,
    pub exe: Option<PathBuf>,
    /// File description of the exe.
    pub description: Option<String>,
    /// AppsFolder display name of the AppUserModelID.
    pub display_name: Option<String>,
}

impl std::fmt::Debug for RawWindow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawWindow").finish_non_exhaustive()
    }
}

/// All top-level windows in stacking order (top first) and the one in the foreground.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub windows: Vec<RawWindow>,
    pub foreground: isize,
}

/// A window of the list before grouping: indexes into the snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listed {
    /// The window the listing rules were checked on.
    pub root: usize,
    /// The window to show and activate: the last active visible popup, or `root`.
    pub target: usize,
    pub is_foreground: bool,
}

fn shown(w: &RawWindow) -> bool {
    w.visible && !w.cloaked && w.class != CORE_WINDOW_CLASS && !w.task_list_deleted
}

fn candidate(w: &RawWindow) -> bool {
    let unowned_or_app = w.owner == 0 || w.app_window;
    let taskbar = w.app_window || !(w.tool_window || w.no_activate);
    shown(w) && unowned_or_app && taskbar
}

fn root_owner(snapshot: &Snapshot, index: &HashMap<isize, usize>, window: isize) -> isize {
    let mut current = window;
    for _ in 0..MAX_OWNERS {
        match index.get(&current).map(|&i| snapshot.windows[i].owner) {
            Some(owner) if owner != 0 => current = owner,
            _ => break,
        }
    }
    current
}

/// The listed windows in the order shown: the foreground one first, other topmost windows
/// after the normal ones, otherwise the stacking order. `excluded` are our own popups.
pub fn listed(snapshot: &Snapshot, excluded: &[isize]) -> Vec<Listed> {
    let windows = &snapshot.windows;
    let index: HashMap<isize, usize> = windows
        .iter()
        .enumerate()
        .map(|(i, w)| (w.window, i))
        .collect();
    let front = snapshot.foreground;
    let front_root = root_owner(snapshot, &index, front);
    let mut found: Vec<(u8, usize, Listed)> = Vec::new();
    for (root, w) in windows.iter().enumerate() {
        if !candidate(w) || excluded.contains(&w.window) {
            continue;
        }
        let target = index
            .get(&w.last_active_popup)
            .copied()
            .filter(|&i| {
                let popup = &windows[i];
                // A popup with its own taskbar button is listed by itself.
                shown(popup) && !popup.app_window && !excluded.contains(&popup.window)
            })
            .unwrap_or(root);
        if windows[target].title.is_empty() && w.title.is_empty() {
            continue;
        }
        let is_foreground = front != 0
            && (windows[target].window == front || w.window == front || w.window == front_root);
        let rank = match (is_foreground, w.topmost) {
            (true, _) => 0,
            (false, false) => 1,
            (false, true) => 2,
        };
        let entry = Listed {
            root,
            target,
            is_foreground,
        };
        found.push((rank, root.min(target), entry));
    }
    found.sort_by_key(|&(rank, position, _)| (rank, position));
    // Two entries may both belong to the foreground owner group; only one is in front.
    let mut entries: Vec<Listed> = found.into_iter().map(|(_, _, entry)| entry).collect();
    if let Some(exact) = entries
        .iter()
        .position(|e| windows[e.target].window == front)
    {
        entries[..=exact].rotate_right(1);
    }
    entries
}

/// Window AppUserModelID, else the process's, else the exe path.
pub fn app_identity(w: &RawWindow) -> String {
    let id = w.window_app_id.as_ref().or(w.process_app_id.as_ref());
    match (id, &w.exe) {
        (Some(id), _) if !id.is_empty() => format!("id:{}", id.to_lowercase()),
        (_, Some(exe)) => format!("exe:{}", exe.to_string_lossy().to_lowercase()),
        _ => format!("pid:{}", w.pid),
    }
}

/// AppsFolder name, else the file description, else the file name without `.exe`.
pub fn app_name(w: &RawWindow) -> String {
    let stem = w.exe.as_ref().and_then(|exe| exe.file_stem());
    [w.display_name.as_deref(), w.description.as_deref()]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|name| !name.is_empty())
        .map(str::to_owned)
        .or_else(|| stem.map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "App".to_owned())
}

/// The title without a trailing separator and app name; the column names the app already.
pub fn short_title<'a>(title: &'a str, app: &str) -> &'a str {
    let app = app.to_lowercase();
    SEPARATORS
        .iter()
        .flat_map(|separator| {
            title
                .match_indices(separator)
                .map(move |(at, _)| (at, at + separator.len()))
        })
        .find(|&(at, rest)| at > 0 && title[rest..].to_lowercase() == app)
        .map_or(title, |(at, _)| &title[..at])
}
