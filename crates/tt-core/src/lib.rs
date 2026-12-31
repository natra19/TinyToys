//! Pure logic shared by the app shell and every tool: settings, hotkeys, data paths and the
//! module contract. No Win32.

pub mod append;
pub mod awake;
pub mod capture;
pub mod color;
pub mod convert;
pub mod fold;
pub mod hotkey;
pub mod module;
pub mod notes;
pub mod paths;
pub mod perf;
pub mod quick_access;
pub mod replace;
pub mod resample;
pub mod settings;
pub mod switcher;
pub mod units;
pub mod xml_guard;

pub use hotkey::{Hotkey, HotkeyError, Key, Modifiers};
pub use module::{
    ActionRef, AppHost, Appearance, HighContrast, HotkeyBinding, HotkeyConflict, Module,
    ModuleContext, ModuleError, ModuleId, Notice, NoticeAction, Rgb, SettingsEdit, SystemEvent,
    TrayItem, find_conflicts,
};
pub use paths::{AppPaths, Environment, PathsError};
pub use settings::{Settings, SettingsError, SettingsStore, SettingsWarning};
