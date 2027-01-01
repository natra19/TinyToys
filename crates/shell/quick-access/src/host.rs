//! What the popup needs from the app shell. Every method is called on the UI thread.

use std::path::PathBuf;

use tt_core::quick_access::ToolAction;
use tt_core::{Appearance, ModuleId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolState {
    On,
    /// Switched off.
    Off,
    /// Not part of this build: its actions are not offered.
    Absent,
    /// Stopped after an error.
    Failed,
}

pub trait Host {
    fn tool_state(&self, module: ModuleId) -> ToolState;
    /// Give `action.module_action()` to the module's `on_action`, as a tray entry does. The
    /// popup is gone, the window that was in front has the focus again, and this is called on
    /// a later turn of the event loop.
    fn run_action(&self, action: ToolAction);
    /// The settings window on this tool's page.
    fn open_tool_page(&self, module: ModuleId);
    /// The settings window on the Quick Access page.
    fn open_settings(&self);
    /// The settings window on the Overview.
    fn open_app_window(&self);
    /// The `Show TinyToys tools` setting, asked at each opening.
    fn show_tools(&self) -> bool;
    /// The `Recent` setting.
    fn recent_enabled(&self) -> bool;
    /// `Turn off` and `Turn on` of the Recent view.
    fn set_recent_enabled(&self, on: bool);
    /// A short message that does not take focus.
    fn notice(&self, text: String);
    /// The folder `quick-access.toml` lives in.
    fn data_dir(&self) -> PathBuf;
    /// The theme in force, asked at each opening.
    fn appearance(&self) -> Appearance;
}
