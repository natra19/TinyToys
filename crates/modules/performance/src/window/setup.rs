//! What runs once when the window opens, what the module later tells the window, and what
//! only tests call.

#[cfg(test)]
use std::path::PathBuf;

use slint::ComponentHandle;
use tt_core::Hotkey;
use tt_core::settings::{Performance as Stored, PerformanceTab, UpdateSeconds};

#[cfg(test)]
use super::OpenWindow;
use super::{Inner, tab_index};
#[cfg(test)]
use crate::ui::PerfWindow;
use crate::ui::{ConnData, FileData, PerfData, ProcData, SysData};

impl Inner {
    /// A new window learns whether this build has the overlay, whether it is on, and its
    /// toggle's shortcut for the button in the strip.
    pub(super) fn overlay_started(&self, present: bool, on: bool, hotkey: Option<Hotkey>) {
        self.state.borrow_mut().overlay_hotkey = hotkey;
        self.ui.set_has_overlay(present);
        self.ui.set_overlay_shown(on);
        self.ui.set_overlay_hint(overlay_tooltip(on, hotkey).into());
    }

    /// The overlay was turned on or off, by the button, the hotkey, the tray, the settings
    /// page or a failure: the toggle follows.
    pub(super) fn overlay_shown(&self, on: bool) {
        self.ui.set_overlay_shown(on);
        self.overlay_hint();
    }

    /// Writes the toggle's tooltip again: its verb follows the state, its shortcut the settings.
    pub(super) fn overlay_hint(&self) {
        let hotkey = self.state.borrow().overlay_hotkey;
        let text = overlay_tooltip(self.ui.get_overlay_shown(), hotkey);
        self.ui.set_overlay_hint(text.into());
    }
}

/// What the toggle does, with the shortcut in brackets when one is set.
fn overlay_tooltip(on: bool, hotkey: Option<Hotkey>) -> String {
    let verb = if on { "Hide" } else { "Show" };
    match hotkey {
        Some(hotkey) => format!("{verb} the overlay ({hotkey})"),
        None => format!("{verb} the overlay"),
    }
}

impl Inner {
    pub(super) fn connect_models(&self) {
        let state = self.state.borrow();
        let data = self.ui.global::<ProcData<'_>>();
        data.set_rows(state.procs.model.clone().into());
        state.perf.connect(&self.ui);
        state.system.connect(&self.ui);
        drop(state);
        self.connect_connections();
        self.models.connect(&self.ui);
        self.ui
            .global::<FileData<'_>>()
            .set_rows(self.file_rows.clone().into());
    }

    pub(super) fn start(&self, stored: &Stored) {
        let data = self.ui.global::<ProcData<'_>>();
        data.set_grouped(stored.group_by_app);
        data.set_take_focus(true);
        self.ui.global::<PerfData<'_>>().set_take_focus(true);
        self.ui.global::<SysData<'_>>().set_take_focus(true);
        self.ui.global::<ConnData<'_>>().set_take_focus(true);
        self.ui.set_tab(tab_index(stored.last_tab));
        self.show_settings();
        self.apply_demand();
        self.render();
        if stored.last_tab == PerformanceTab::System {
            self.system_opened();
        }
    }

    pub(super) fn show_settings(&self) {
        let state = self.state.borrow();
        let data = self.ui.global::<PerfData<'_>>();
        data.set_interval(match state.seconds {
            UpdateSeconds::One => 0,
            UpdateSeconds::Two => 1,
            UpdateSeconds::Five => 2,
        });
        data.set_paused(state.view.paused);
        self.ui
            .global::<ProcData<'_>>()
            .set_grouped(state.procs.chosen.group_by_app());
    }

    /// Puts the keyboard into the list or the rail, whether it exists yet or not.
    pub(super) fn take_keyboard(&self) {
        self.ui.invoke_hold_keyboard();
        self.focus_list();
        let data = self.ui.global::<PerfData<'_>>();
        data.set_focus_serial(data.get_focus_serial() + 1);
        self.focus_system();
        self.focus_connections();
    }
}

#[cfg(test)]
impl OpenWindow {
    pub(crate) fn ui(&self) -> &PerfWindow {
        &self.inner.ui
    }

    pub(crate) fn modifiers(&self, control: bool, alt: bool) {
        self.inner.change_freeze(|f| f.modifiers(control, alt));
    }

    pub(crate) fn focused(&self, focused: bool) {
        self.inner.change_freeze(|f| f.focused(focused));
    }

    pub(crate) fn dropped(&self, path: PathBuf) {
        self.inner.file_dropped(path);
    }

    /// What the winit hook reports.
    pub(crate) fn minimized(&self, minimized: bool) {
        self.inner.minimized(minimized);
    }
}
