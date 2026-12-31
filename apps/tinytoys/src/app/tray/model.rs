//! What the tray menu holds in the current state of the app.

use tt_core::{Hotkey, ModuleId, TrayItem};

use crate::catalog::TOOLS;

pub(super) const OPEN_TINYTOYS: &str = "Open TinyToys";
pub(super) const OPEN_TINYTOYS_ACTION: &str = "open-tinytoys";
pub(super) const QUICK_ACCESS: &str = "Quick Access";
pub(super) const OPEN_QUICK_ACCESS: &str = "open-quick-access";

pub(super) const CAPTURE: &str = "Capture screen";
pub(super) const CAPTURE_WINDOW: &str = "Capture active window";
pub(super) const RECORD: &str = "Record screen";
pub(super) const PICK_COLOR: &str = "Pick a color";
pub(super) const NEW_NOTE: &str = "New note";
pub(super) const PERFORMANCE: &str = "Performance";
pub(super) const KEEP_AWAKE: &str = "Keep awake";

/// The entries that are there while their tool is on: tool, action id and name.
const HIGHLIGHTS: [(ModuleId, &str, &str); 7] = [
    (ModuleId::ScreenCapture, screen_capture::CAPTURE, CAPTURE),
    (
        ModuleId::ScreenCapture,
        screen_capture::CAPTURE_ACTIVE_WINDOW,
        CAPTURE_WINDOW,
    ),
    (ModuleId::ScreenCapture, screen_capture::RECORD, RECORD),
    (ModuleId::ColorPicker, "pick-color", PICK_COLOR),
    (ModuleId::DeskNotes, "new-note", NEW_NOTE),
    (ModuleId::Performance, "open-performance", PERFORMANCE),
    (ModuleId::Awake, "awake-toggle", KEEP_AWAKE),
];

/// The app's state, as far as the menu shows it.
pub(super) struct State<'a> {
    pub(super) quick_access: bool,
    pub(super) awake: bool,
    /// Whether a tool is on and running.
    pub(super) runs: &'a dyn Fn(ModuleId) -> bool,
    /// What the running modules offer: entries for what is going on right now.
    pub(super) offered: &'a [(ModuleId, Vec<TrayItem>)],
    /// The hotkey registered for an action now.
    pub(super) shortcut: &'a dyn Fn(&str) -> Option<Hotkey>,
    /// Whether the Windows capture keys start captures: they are what people press.
    pub(super) windows_keys: bool,
}

impl State<'_> {
    /// The keys shown beside an action.
    fn keys(&self, action: &str) -> Option<String> {
        let windows = match action {
            screen_capture::CAPTURE => Some("PrtSc"),
            screen_capture::CAPTURE_ACTIVE_WINDOW => Some("Alt+PrtSc"),
            screen_capture::RECORD => Some("Win+Shift+R"),
            _ => None,
        };
        if let Some(keys) = windows.filter(|_| self.windows_keys) {
            return Some(keys.to_owned());
        }
        // the menu's action takes the window from before it, the shortcut's the one in front
        let action = if action == screen_capture::CAPTURE_ACTIVE_WINDOW {
            screen_capture::CAPTURE_WINDOW
        } else {
            action
        };
        (self.shortcut)(action).map(|hotkey| hotkey.to_string())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub(super) tool: ModuleId,
    pub(super) action: String,
    /// The name, then a tab and the shortcut.
    pub(super) label: String,
    pub(super) enabled: bool,
    pub(super) checked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Menu {
    /// The `Open TinyToys` entry, with its really-registered shortcut if any.
    pub(super) open: String,
    /// The Quick Access entry, while it is on.
    pub(super) quick: Option<String>,
    pub(super) tools: Vec<Row>,
    pub(super) running: Vec<Row>,
}

impl Default for Menu {
    fn default() -> Self {
        Self {
            open: OPEN_TINYTOYS.to_owned(),
            quick: None,
            tools: Vec::new(),
            running: Vec::new(),
        }
    }
}

/// A Windows menu reads one `&` as "underline the next character" and a tab as the start of
/// the shortcut column.
fn labelled(name: &str, shortcut: Option<String>) -> String {
    let name = name.replace('&', "&&").replace('\t', " ");
    match shortcut {
        Some(keys) => format!("{name}\t{keys}"),
        None => name,
    }
}

pub(super) fn is_recording(offered: &[(ModuleId, Vec<TrayItem>)]) -> bool {
    offered.iter().any(|(module, items)| {
        *module == ModuleId::ScreenCapture
            && items
                .iter()
                .any(|item| item.action == screen_capture::STOP_RECORDING)
    })
}

pub(super) fn build(state: &State<'_>) -> Menu {
    let recording = is_recording(state.offered);
    let open = labelled(OPEN_TINYTOYS, state.keys(OPEN_TINYTOYS_ACTION));
    let quick = state
        .quick_access
        .then(|| labelled(QUICK_ACCESS, state.keys(OPEN_QUICK_ACCESS)));
    let tools = HIGHLIGHTS
        .iter()
        .filter(|(tool, action, _)| {
            // `Stop recording` takes its place while one runs
            (state.runs)(*tool) && !(recording && *action == screen_capture::RECORD)
        })
        .map(|&(tool, action, name)| Row {
            tool,
            action: action.to_owned(),
            label: labelled(name, state.keys(action)),
            enabled: true,
            checked: tool == ModuleId::Awake && state.awake,
        })
        .collect();
    let running = state
        .offered
        .iter()
        .flat_map(|(tool, items)| items.iter().map(move |item| (*tool, item)))
        .map(|(tool, item)| {
            // the record shortcut is what stops a recording
            let action = if item.action == screen_capture::STOP_RECORDING {
                screen_capture::RECORD
            } else {
                &item.action
            };
            Row {
                tool,
                action: item.action.clone(),
                label: labelled(&item.label, state.keys(action)),
                enabled: item.enabled,
                checked: false,
            }
        })
        .collect();
    Menu {
        open,
        quick,
        tools,
        running,
    }
}

/// The position of a tool in [`TOOLS`], which is how the menu names it.
pub(super) fn position(tool: ModuleId) -> i32 {
    let at = TOOLS.iter().position(|other| *other == tool);
    at.and_then(|at| i32::try_from(at).ok()).unwrap_or(-1)
}
