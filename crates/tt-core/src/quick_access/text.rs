//! The messages of the spec.

use crate::ModuleId;

#[cfg(test)]
mod tests;

pub const DEFAULT_GROUP_NAME: &str = "Group";
pub const NEW_GROUP_NAME: &str = "New group";
pub const FIRST_APPS_GROUP_NAME: &str = "Apps";

pub const INVALID_LAYOUT: &str = "Quick Access layout was invalid. The default layout is in use.";
pub const UNREADABLE_LAYOUT: &str = "Couldn't read your Quick Access layout.";
pub const NEWER_LAYOUT: &str = "This layout was made by a newer TinyToys. Editing is off.";
pub const SAVE_FAILED: &str = "Couldn't save your layout.";
pub const OPEN_FAILED: &str = "Couldn't open Quick Access.";
pub const APPS_FAILED: &str = "Couldn't read the installed apps.";
pub const ALREADY_ADDED: &str = "Already added.";

pub const EMPTY_GROUP: &str = "No items yet.";
pub const INVITE: (&str, &str) = ("Add your apps", "Nothing is pinned here yet.");
pub const IMPORTING: &str = "Reading your Start menu…";
pub const NOTHING_TO_IMPORT: &str = "Couldn't find any apps pinned in Start.";
pub const ALL_IMPORTED: &str = "Everything pinned in Start is already here.";

pub fn imported(apps: usize) -> String {
    let noun = if apps == 1 { "app" } else { "apps" };
    format!("Added {apps} {noun} from Start.")
}
pub const MISSING_BODY: &str = "It was moved, renamed or deleted.";

pub fn nothing_matches(query: &str) -> String {
    format!("Nothing matches “{query}”")
}
pub const NOTHING_MATCHES_BODY: &str = "Try another name or clear your search.";
pub const SEARCH_APPS_FAILED_BODY: &str = "No pinned matches. Installed apps unavailable.";
pub const SEARCHING_APPS: &str = "Searching installed apps…";
pub const READING_APPS: &str = "Reading installed apps…";
pub const NO_INSTALLED_APPS: &str = "No installed apps found";
pub const PICKER_NOTHING_MATCHES_BODY: &str = "Use Browse to add a file or folder.";

pub const RECENT_HEADING: &str = "Recent";
pub const RECENT_OFF_TITLE: &str = "Recent is off";
pub const RECENT_OFF_BODY: &str = "Turn on Recent to see open apps and apps opened here.";
pub const RECENT_EMPTY_TITLE: &str = "No recent apps";
pub const RECENT_EMPTY_BODY: &str =
    "Open apps and apps you launch from Quick Access will appear here.";
pub const RECENT_CLEAR_TITLE: &str = "Clear recent apps?";
pub const RECENT_CLEAR_BODY: &str =
    "Your pins stay where they are. Apps that are open now will appear again.";
pub const RECENT_TURN_OFF_TITLE: &str = "Turn off Recent and clear it?";
pub const RECENT_TURN_OFF_BODY: &str =
    "Saved launch history is removed. Your pins stay where they are.";
pub const RECENT_OFF_CLEAR_FAILED: &str = "Recent is off. Couldn't clear saved history.";
pub const RECENT_SAVE_FAILED: &str = "Recent couldn't be saved on this PC.";

pub const GROUP_UNKNOWN_DATA: &str = "This group contains data from another version.";
pub const DRAG_PROMPT: &str = "Centre to group · Edge to move · Esc cancels";
pub const GROUP_PARTNER_PROMPT: &str = "Choose another pin · Esc cancels";
pub const PIN_TO_PINNED: &str = "Pin to Pinned";

pub fn group_created() -> &'static str {
    "Group created"
}

pub fn moved_to(group: &str) -> String {
    format!("Moved to {group}")
}

pub fn ungrouped(group: &str) -> String {
    format!("Ungrouped {group}")
}

pub fn release_to_group(name: &str) -> String {
    format!("Release to group with {name}")
}

pub fn add_to_folder(name: &str) -> String {
    format!("Add to {name}")
}

pub fn move_before(name: &str) -> String {
    format!("Move before {name}")
}

pub fn move_after(name: &str) -> String {
    format!("Move after {name}")
}

pub fn delete_folder_title(pins: usize) -> String {
    if pins == 0 {
        "Delete empty group?".to_owned()
    } else if pins == 1 {
        "Remove 1 pin?".to_owned()
    } else {
        format!("Remove {pins} pins?")
    }
}

pub const DELETE_FOLDER_BODY: &str = "Apps and files stay on this PC.";

pub fn folder_accessible_name(name: &str, count: usize, running: bool) -> String {
    let noun = if count == 1 { "app" } else { "apps" };
    let suffix = if running { ", running" } else { "" };
    format!("{name}, group, {count} {noun}{suffix}")
}

pub fn added(item: &str, group: &str) -> String {
    format!("Added “{item}” to {group}.")
}

pub fn removed(item: &str) -> String {
    format!("Removed {item}")
}

pub fn deleted_group(group: &str, items: usize) -> String {
    if items == 0 {
        format!("Deleted {group}")
    } else {
        let noun = if items == 1 { "pin" } else { "pins" };
        format!("Deleted {group} and {items} {noun}")
    }
}

pub fn located(item: &str) -> String {
    format!("Located “{item}”.")
}

/// Title and body of the card for an action of a tool that is off or stopped.
pub fn tool_off_card(tool: ModuleId, item: &str, failed: bool) -> (String, String) {
    let tool = tool.display_name();
    if failed {
        let title = format!("{tool} stopped after an error.");
        (title, String::new())
    } else {
        let body = format!("Turn it on to use “{item}”.");
        (format!("{tool} is off"), body)
    }
}

pub fn open_tool_page(tool: ModuleId) -> String {
    format!("Open {} page", tool.display_name())
}

pub fn missing_title(name: &str) -> String {
    format!("Can't find “{name}”")
}

pub fn windows_title(name: &str, windows: usize) -> String {
    format!("{name}: {windows} windows")
}

pub fn switch_failed(name: &str) -> String {
    format!("Can't switch to “{name}”.")
}

/// A launch failure that shows a bar. A missing target shows the card instead, and a
/// cancelled UAC prompt shows nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchError {
    AccessDenied,
    NoApp,
    Other,
}

pub fn launch_failed(name: &str, error: LaunchError) -> String {
    let reason = match error {
        LaunchError::AccessDenied => "Windows denied access.",
        LaunchError::NoApp => "No app can open this file.",
        LaunchError::Other => "Windows could not start it.",
    };
    format!("Couldn't open “{name}”. {reason}")
}

/// The header hint for the selected item.
pub fn hint(selected_running: bool, filtering: bool) -> &'static str {
    match (selected_running, filtering) {
        (true, _) => "Enter switches, Ctrl+Enter opens a new one",
        (false, true) => "Enter opens",
        (false, false) => "",
    }
}

/// What an item's accessible name ends with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ItemState {
    #[default]
    Normal,
    ToolOff,
    Missing,
    Running,
}

pub fn accessible_name(item: &str, group: &str, state: ItemState) -> String {
    let suffix = match state {
        ItemState::Normal => "",
        ItemState::ToolOff => ", tool off",
        ItemState::Missing => ", target missing",
        ItemState::Running => ", running",
    };
    format!("{item}, {group}{suffix}")
}
