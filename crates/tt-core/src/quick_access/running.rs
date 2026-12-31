//! Which open windows belong to a pinned item. An uncertain match is no match.

use super::Target;
use super::model::comparable_path;

#[cfg(test)]
mod tests;

/// Hosts that run many different programs, so their path says nothing.
const NEVER_BY_PATH: [&str; 8] = [
    "java",
    "javaw",
    "python",
    "pythonw",
    "rundll32",
    "mmc",
    "applicationframehost",
    "update",
];

/// What the window list knows about one window.
#[derive(Clone, Debug, Default)]
pub struct OpenWindow {
    pub app_user_model_id: Option<String>,
    /// The id of the process of a packaged app.
    pub process_app_user_model_id: Option<String>,
    pub exe_path: Option<String>,
}

/// What is known about a pinned item.
#[derive(Clone, Debug, Default)]
pub struct Pinned {
    /// The app id of an app item.
    pub app_id: Option<String>,
    /// The exe of the app entry, the pinned `.exe`, or the shortcut's target.
    pub exe_path: Option<String>,
}

/// Only apps and `.exe` or `.lnk` files can be marked.
pub fn can_be_running(target: &Target) -> bool {
    match target {
        Target::App(_) => true,
        Target::File(path) => {
            let path = path.to_lowercase();
            path.ends_with(".exe") || path.ends_with(".lnk")
        }
        Target::Action(_) | Target::Folder(_) => false,
    }
}

/// Indices of the item's windows, in the order given.
pub fn matching_windows(pinned: &Pinned, windows: &[OpenWindow]) -> Vec<usize> {
    let exe = pinned.exe_path.as_deref().and_then(matchable_path);
    windows
        .iter()
        .enumerate()
        .filter(|(_, window)| belongs(pinned.app_id.as_deref(), exe.as_deref(), window))
        .map(|(i, _)| i)
        .collect()
}

fn belongs(app_id: Option<&str>, exe: Option<&str>, window: &OpenWindow) -> bool {
    if let Some(wanted) = app_id {
        let same = |id: &Option<String>| {
            id.as_deref()
                .is_some_and(|id| id.to_lowercase() == wanted.to_lowercase())
        };
        if same(&window.app_user_model_id) || same(&window.process_app_user_model_id) {
            return true;
        }
        // a window with its own other id (a web app of a browser) is a different app
        if window.app_user_model_id.is_some() {
            return false;
        }
    }
    exe.is_some()
        && window
            .exe_path
            .as_deref()
            .and_then(matchable_path)
            .as_deref()
            == exe
}

fn matchable_path(path: &str) -> Option<String> {
    let path = comparable_path(path);
    let file = path.rsplit('\\').next()?;
    let stem = file.strip_suffix(".exe").unwrap_or(file);
    (!NEVER_BY_PATH.contains(&stem)).then_some(path)
}
