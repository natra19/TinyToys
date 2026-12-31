//! Every text of the window switcher.

use crate::hotkey::{Hotkey, Modifiers};

use super::list::Window;

pub const DIALOG_NAME: &str = "Quick Switch";
pub const SEARCH_PLACEHOLDER: &str = "Type to search";
pub const SEARCH_NAME: &str = "Search windows";
pub const LIST_NAME: &str = "Open windows";
pub const MINIMIZED: &str = "Minimized";
pub const NO_WINDOWS: &str = "No open windows";
pub const NO_WINDOWS_HELP: &str = "Press Esc to close.";
pub const NO_MATCH_HELP: &str = "Press Esc to cancel.";
pub const COULD_NOT_OPEN: &str = "Couldn't open Quick Switch.";
pub const COULD_NOT_LIST: &str = "Couldn't list the open windows.";
pub const SHIFT_REFUSED: &str = "Shift moves back, so the shortcut can't include Shift.";
pub const NOT_RESPONDING: &str = "Can't switch: this window is not responding.";
pub const RUNS_AS_ADMINISTRATOR: &str = "Can't switch: this window runs as administrator.";
pub const SWITCH_FAILED: &str = "Can't switch to this window.";

pub fn no_match(query: &str) -> String {
    format!("No windows match \"{query}\"")
}

pub fn closed_window(title: &str) -> String {
    format!("That window has closed: {title}")
}

pub fn hotkey_in_use(hotkey: Hotkey) -> String {
    format!("{hotkey} is in use. Choose another.")
}

/// `required` are the modifiers of the registered hotkey.
pub fn hold_hint(required: Modifiers) -> String {
    let names: Vec<&str> = [
        (Modifiers::CTRL, "Ctrl"),
        (Modifiers::WIN, "Win"),
        (Modifiers::ALT, "Alt"),
    ]
    .into_iter()
    .filter(|&(m, _)| required.contains(m))
    .map(|(_, name)| name)
    .collect();
    format!(
        "Release {} to switch \u{b7} Ctrl to search \u{b7} Click outside to cancel",
        names.join("+")
    )
}

/// `count` is `(found, total)`, given only while there is a query.
pub fn search_hint(count: Option<(usize, usize)>) -> String {
    search_hint_for(count, false)
}

/// Hint for search mode; names "app" when digits 1–9 pick apps (`List`/`Compact`).
pub fn search_hint_for(count: Option<(usize, usize)>, fold_apps: bool) -> String {
    let keys = if fold_apps {
        "Enter to switch \u{b7} Alt+1\u{2013}9 for app \u{b7} Esc"
    } else {
        "Enter to switch \u{b7} Alt+1\u{2013}9 to pick \u{b7} Esc"
    };
    match count {
        Some((found, total)) => format!("{found} of {total} \u{b7} {keys}"),
        None => keys.to_owned(),
    }
}

/// Accessible name of a row.
pub fn item_name(window: &Window, app: &str) -> String {
    let mut name = format!("{}, {app}", window.title);
    for (on, state) in [
        (window.minimized, ", Minimized"),
        (window.elevated, ", Runs as administrator"),
        (window.hung, ", Not responding"),
    ] {
        if on {
            name.push_str(state);
        }
    }
    name
}
