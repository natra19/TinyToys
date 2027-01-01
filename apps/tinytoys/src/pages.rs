//! Each tool connects its own settings groups here, in its own file.

use std::rc::Rc;

use tt_core::{ModuleId, Settings};

use crate::app::App;
use crate::modules::Shared;
use crate::ui::MainWindow;

/// Every page of the TinyToys settings window, mapped in one place to `MainWindow.page`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Overview,
    Tool(ModuleId),
    QuickAccess,
    QuickSwitch,
    #[cfg(test)]
    Shortcuts,
    #[cfg(test)]
    General,
    #[cfg(test)]
    About,
}

impl Page {
    /// The `MainWindow.page` index: `0` Overview, `1..=TOOLS.len()` tools in
    /// [`crate::catalog::TOOLS`] order, then Quick Access, Quick Switch, Shortcuts, General
    /// and About.
    pub(crate) fn index(self) -> i32 {
        let tools = crate::catalog::TOOLS.len();
        let position = match self {
            Self::Overview => 0,
            Self::Tool(module) => crate::catalog::TOOLS
                .iter()
                .position(|tool| *tool == module)
                .map_or(0, |at| at + 1),
            Self::QuickAccess => tools + 1,
            Self::QuickSwitch => tools + 2,
            #[cfg(test)]
            Self::Shortcuts => tools + 3,
            #[cfg(test)]
            Self::General => tools + 4,
            #[cfg(test)]
            Self::About => tools + 5,
        };
        i32::try_from(position).unwrap_or_default()
    }
}

mod advanced_copy;
mod always_on_top;
pub(crate) mod awake;
mod color_picker;
pub(crate) mod compare_format;
pub(crate) mod converter;
mod desk_notes;
mod folder;
pub(crate) mod http_client;
pub(crate) mod performance;
mod quick_access;
pub(crate) mod quick_switch;
pub(crate) mod screen_capture;

/// Called for every new settings window.
pub(crate) fn wire(window: &MainWindow, app: &Rc<App>) {
    advanced_copy::wire(window, app);
    always_on_top::wire(window, app);
    color_picker::wire(window, app);
    awake::wire(window, app);
    desk_notes::wire(window, app);
    converter::wire(window, app);
    compare_format::wire(window, app);
    performance::wire(window, app);
    quick_access::wire(window, app);
    quick_switch::wire(window, app);
    screen_capture::wire(window, app);
    http_client::wire(window, app);
}

/// Called whenever the window is redrawn.
pub(crate) fn refresh(window: &MainWindow, settings: &Settings, shared: &Shared) {
    advanced_copy::refresh(window, settings, &shared.advanced_copy);
    always_on_top::refresh(window, settings, &shared.always_on_top);
    awake::refresh(window, settings, &shared.awake);
    color_picker::refresh(window, settings, &shared.color_picker);
    desk_notes::refresh(window, settings);
    converter::refresh(window, settings);
    compare_format::refresh(window, settings);
    performance::refresh(window, settings, &shared.performance);
    quick_access::refresh(window, settings);
    quick_switch::refresh(window, settings);
    screen_capture::refresh(window, settings);
    http_client::refresh(window, settings);
}
