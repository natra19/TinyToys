//! The contract between the app shell and a tool. Everything here runs on the UI thread.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use crate::{AppPaths, Hotkey, Settings};

mod appearance;
mod conflict;

pub use appearance::{Appearance, HighContrast, Rgb};
pub use conflict::{ActionRef, HotkeyConflict, find_conflicts};

/// The tools, in the order they are listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModuleId {
    AdvancedCopy,
    DeskNotes,
    AlwaysOnTop,
    ColorPicker,
    Awake,
    Converter,
    CompareFormat,
    Performance,
    ScreenCapture,
    HttpClient,
}

impl ModuleId {
    pub const ALL: [Self; 10] = [
        Self::AdvancedCopy,
        Self::DeskNotes,
        Self::AlwaysOnTop,
        Self::ColorPicker,
        Self::Awake,
        Self::Converter,
        Self::CompareFormat,
        Self::Performance,
        Self::ScreenCapture,
        Self::HttpClient,
    ];

    /// Stable id, also the name of the tool's settings table.
    pub fn id(self) -> &'static str {
        match self {
            Self::AdvancedCopy => "advanced_copy",
            Self::DeskNotes => "desk_notes",
            Self::AlwaysOnTop => "always_on_top",
            Self::ColorPicker => "color_picker",
            Self::Awake => "awake",
            Self::Converter => "converter",
            Self::CompareFormat => "compare_format",
            Self::Performance => "performance",
            Self::ScreenCapture => "screen_capture",
            Self::HttpClient => "http_client",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::AdvancedCopy => "Advanced Copy",
            Self::DeskNotes => "Desk Notes",
            Self::AlwaysOnTop => "Always On Top",
            Self::ColorPicker => "Color Picker",
            Self::Awake => "Awake",
            Self::Converter => "Converter",
            Self::CompareFormat => "Compare & Format",
            Self::Performance => "Performance",
            Self::ScreenCapture => "Screen Capture",
            Self::HttpClient => "HTTP Client",
        }
    }
}

/// One action a module wants a global hotkey for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotkeyBinding {
    pub action: &'static str,
    pub label: &'static str,
    /// `None` when the user left the action unassigned.
    pub preferred: Option<Hotkey>,
    /// Tried when `preferred` cannot be registered.
    pub fallback: Option<Hotkey>,
}

impl HotkeyBinding {
    pub fn new(action: &'static str, label: &'static str, preferred: Option<Hotkey>) -> Self {
        Self {
            action,
            label,
            preferred,
            fallback: None,
        }
    }

    /// Adds `fallback` only while the preferred hotkey is still `default`: a hotkey the user
    /// chose is never silently replaced.
    pub fn with_fallback(mut self, default: Option<Hotkey>, fallback: Hotkey) -> Self {
        self.fallback = (self.preferred == default && default.is_some()).then_some(fallback);
        self
    }
}

/// A button on a notice. The app hands `id` to [`Module::on_action`] of the sender.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoticeAction {
    pub label: String,
    pub id: &'static str,
}

/// One entry a module adds to the tray menu. Picking it calls [`Module::on_action`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayItem {
    pub label: String,
    pub action: String,
    pub enabled: bool,
    pub checked: bool,
    /// A submenu. An entry with children does nothing when picked.
    pub children: Vec<TrayItem>,
}

impl TrayItem {
    /// An enabled, unchecked entry without a submenu.
    pub fn new(label: impl Into<String>, action: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            action: action.into(),
            enabled: true,
            checked: false,
            children: Vec::new(),
        }
    }
}

/// A short message that does not take focus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    pub action: Option<NoticeAction>,
}

/// Something that happened to the machine or the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemEvent {
    /// Woke from sleep or hibernation.
    Resumed,
    /// The clock or the time zone changed.
    TimeChanged,
    /// Monitors were added, removed or rearranged.
    DisplayChanged,
    /// A Windows setting changed, for example the theme or colours.
    SettingsChanged,
}

/// A change to the settings, run later on the UI thread.
pub type SettingsEdit = Box<dyn FnOnce(&mut Settings)>;

/// What the app shell does for modules. Implementations must tolerate being called from inside
/// any [`Module`] method: requests are queued, questions answer at once.
pub trait AppHost {
    fn show_notice(&self, from: ModuleId, notice: Notice);
    /// The module's status line or tray state changed.
    fn refresh_status(&self);
    fn open_settings(&self, page: ModuleId);
    fn edit_settings(&self, edit: SettingsEdit);
    /// A panic was caught in one of the module's own entry points.
    fn report_failure(&self, module: ModuleId);
    fn appearance(&self) -> Appearance;
    fn play_sounds(&self) -> bool;
}

/// A module's handle to the app. Cheap to clone.
#[derive(Clone)]
pub struct ModuleContext {
    module: ModuleId,
    host: Rc<dyn AppHost>,
    paths: Rc<AppPaths>,
}

impl ModuleContext {
    pub fn new(module: ModuleId, host: Rc<dyn AppHost>, paths: Rc<AppPaths>) -> Self {
        Self {
            module,
            host,
            paths,
        }
    }

    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    pub fn show_notice(&self, text: impl Into<String>) {
        self.send(text.into(), None);
    }

    pub fn show_notice_with_action(&self, text: impl Into<String>, action: NoticeAction) {
        self.send(text.into(), Some(action));
    }

    pub fn refresh_status(&self) {
        self.host.refresh_status();
    }

    pub fn open_settings(&self, page: ModuleId) {
        self.host.open_settings(page);
    }

    /// Changes the settings like the settings window does: saved, and every module is told
    /// through [`Module::settings_changed`]. Happens after the current call returns.
    pub fn edit_settings(&self, edit: impl FnOnce(&mut Settings) + 'static) {
        self.host.edit_settings(Box::new(edit));
    }

    /// The theme for the module's own windows. Ask again on `settings_changed` and on
    /// [`SystemEvent::SettingsChanged`].
    pub fn appearance(&self) -> Appearance {
        self.host.appearance()
    }

    /// The "Play sounds" setting.
    pub fn play_sounds(&self) -> bool {
        self.host.play_sounds()
    }

    /// Wraps an entry point the app does not call itself, such as a Slint callback or a timer.
    /// A panic is caught, the module is reported as failed and stopped, and `None` returned.
    pub fn guard<T>(&self, run: impl FnOnce() -> T) -> Option<T> {
        let result = catch_unwind(AssertUnwindSafe(run)).ok();
        if result.is_none() {
            self.host.report_failure(self.module);
        }
        result
    }

    fn send(&self, text: String, action: Option<NoticeAction>) {
        self.host.show_notice(self.module, Notice { text, action });
    }
}

/// Why a module could not start.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct ModuleError(Box<dyn std::error::Error + Send + Sync>);

impl ModuleError {
    /// Wraps an error or a message.
    pub fn new(source: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        Self(source.into())
    }
}

/// A tool that can be switched on and off.
pub trait Module {
    fn id(&self) -> ModuleId;
    /// The hotkeys wanted with these settings. The app registers them.
    fn hotkeys(&self, settings: &Settings) -> Vec<HotkeyBinding>;
    fn start(&mut self, context: ModuleContext, settings: &Settings) -> Result<(), ModuleError>;
    /// Releases every hook, hotkey, window and thread.
    fn stop(&mut self);
    /// Runs the action of a hotkey, a notice button or a tray entry.
    fn on_action(&mut self, action: &str);
    fn settings_changed(&mut self, settings: &Settings);
    fn on_system_event(&mut self, _event: SystemEvent) {}
    /// A short live line for the Overview page.
    fn status(&self) -> String;
    /// Entries for the tray menu.
    fn tray_items(&self) -> Vec<TrayItem> {
        Vec::new()
    }
    /// Asked when the user quits, never at the end of the Windows session: `Some` is a question
    /// to put to the user before quitting. A module saves what it can before answering.
    fn quit_objection(&mut self) -> Option<String> {
        None
    }
    /// Replaces the tray tooltip while there is something to tell (Awake). Read again after
    /// [`ModuleContext::refresh_status`].
    fn tray_tooltip(&self) -> Option<String> {
        None
    }
    /// True while the tool is doing something the tray icon should show (Awake).
    fn is_active(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests;
