//! The tool actions that can be pinned or shown in the rail, and the group of Start's pins.

use crate::ModuleId;

use super::{Group, Icon, Size};

#[cfg(test)]
mod tests;

macro_rules! tool_actions {
    ($($variant:ident = $id:literal, $name:literal, $module:ident, $run:literal;)+) => {
        /// A tool action that does not act on the focused window.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum ToolAction {
            $($variant,)+
        }

        impl ToolAction {
            /// In the order of the default group and of the picker.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            /// The stable id stored in the file.
            pub fn id(self) -> &'static str {
                match self {
                    $(Self::$variant => $id,)+
                }
            }

            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)+
                }
            }

            pub fn module(self) -> ModuleId {
                match self {
                    $(Self::$variant => ModuleId::$module,)+
                }
            }

            /// The id to give the module's `on_action`.
            pub fn module_action(self) -> &'static str {
                match self {
                    $(Self::$variant => $run,)+
                }
            }
        }
    };
}

tool_actions!(
    PickColor = "pick-color", "Pick a color", ColorPicker, "pick-color";
    AwakeToggle = "awake-toggle", "Turn Awake on or off", Awake, "awake-toggle";
    NewNote = "new-note", "New note", DeskNotes, "new-note";
    NewChecklist = "new-checklist", "New checklist", DeskNotes, "new-checklist";
    NoteFromClipboard = "note-from-clipboard", "Note from clipboard", DeskNotes, "note-from-clipboard";
    ToggleNotes = "toggle-notes", "Hide or show all notes", DeskNotes, "toggle-notes";
    AllNotes = "all-notes", "All notes", DeskNotes, "all-notes";
    OpenConverter = "open-converter", "Open Converter", Converter, "show-converter";
    OpenCompareFormat = "open-compare-format", "Open Compare & Format", CompareFormat, "open-compare-format";
    OpenPerformance = "open-performance", "Open Performance", Performance, "show-performance";
    CaptureScreen = "capture-screen", "Capture screen", ScreenCapture, "capture-screen";
    CaptureActiveWindow = "capture-active-window", "Capture active window", ScreenCapture, "capture-active-window";
    CaptureLastRegion = "capture-last-region", "Capture last region", ScreenCapture, "capture-last-region";
    OpenLibrary = "open-library", "Captures", ScreenCapture, "open-library";
    OpenHttpClient = "open-http-client", "HTTP Client", HttpClient, "open-http-client";
);

impl ToolAction {
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|action| action.id() == id)
    }
}

/// The entries of the TinyToys rail, in order, with the names they have there.
pub const RAIL_ACTIONS: [(ToolAction, &str); 6] = [
    (ToolAction::CaptureScreen, "Capture screen"),
    (ToolAction::PickColor, "Pick a color"),
    (ToolAction::NewNote, "New note"),
    (ToolAction::OpenConverter, "Converter"),
    (ToolAction::OpenPerformance, "Performance"),
    (ToolAction::OpenHttpClient, "HTTP Client"),
];

/// The group the pins of Start are imported into.
pub const PINNED_GROUP_NAME: &str = "Pinned";

/// An empty group for imported apps: wide, neutral, tiles, marked as the loose section.
pub fn pinned_group() -> Group {
    let mut group = Group::new(PINNED_GROUP_NAME);
    group.icon = Icon::Star;
    group.size = Size::Wide;
    group.loose = Some(true);
    group
}
