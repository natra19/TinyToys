//! The parts of the app shell that have their own hotkeys: what they are and what a press of
//! one tells the popup behind it.

use std::time::Instant;

use tt_core::{Hotkey, ModuleId, Settings};

/// The name of the Quick Access feature.
pub(crate) const QUICK_ACCESS_NAME: &str = "Quick Access";
/// The name of the Quick Switch feature.
pub(crate) const QUICK_SWITCH_NAME: &str = "Quick Switch";
/// The name of the app itself.
pub(crate) const APP_NAME: &str = "TinyToys";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShellAction {
    QuickAccess,
    WindowSwitcher,
    OpenWindow,
}

impl ShellAction {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::QuickAccess => QUICK_ACCESS_NAME,
            Self::WindowSwitcher => QUICK_SWITCH_NAME,
            Self::OpenWindow => APP_NAME,
        }
    }

    pub(crate) fn slug(self) -> &'static str {
        match self {
            Self::QuickAccess => "quick-access",
            Self::WindowSwitcher => "quick-switch",
            Self::OpenWindow => "open-tinytoys",
        }
    }

    /// The action id, used in accessible ids like a tool's action.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::QuickAccess => "open-quick-access",
            Self::WindowSwitcher => "open-window-switcher",
            Self::OpenWindow => "open-tinytoys",
        }
    }

    pub(crate) fn enabled(self, settings: &Settings) -> bool {
        match self {
            Self::QuickAccess => settings.quick_access.enabled,
            Self::WindowSwitcher => settings.window_switcher.enabled,
            Self::OpenWindow => true,
        }
    }

    /// Hold mode: the key repeats, and Shift and Ctrl variants are registered besides it.
    pub(crate) fn holds(self) -> bool {
        self == Self::WindowSwitcher
    }
}

/// Which of the hotkeys of an action was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Press {
    /// The hotkey itself, or a repeat of it.
    Forward,
    /// With Shift added.
    Back,
    /// With Ctrl added.
    Pin,
}

/// One press of a shell hotkey.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ShellPress {
    pub(crate) action: ShellAction,
    pub(crate) press: Press,
    /// The forward hotkey that is registered now (the chosen one or the fallback): its
    /// modifiers are the ones to hold.
    pub(crate) chord: Hotkey,
    /// When Windows delivered the press.
    pub(crate) at: Instant,
}

/// Who a hotkey belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owner {
    Tool(ModuleId),
    Shell(ShellAction),
}

impl Owner {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Tool(module) => module.display_name(),
            Self::Shell(action) => action.name(),
        }
    }
}
