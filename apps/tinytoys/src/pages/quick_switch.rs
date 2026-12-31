//! Data and callbacks of `ui/pages/quick-switch.slint`.

use std::rc::Rc;

use slint::ComponentHandle;
use tt_core::Settings;

use crate::app::App;
use crate::shell::ShellAction;
use crate::ui::{MainWindow, QuickSwitchState};

pub(super) fn wire(window: &MainWindow, app: &Rc<App>) {
    let state = window.global::<QuickSwitchState>();
    let weak = Rc::downgrade(app);
    state.on_set_enabled(move |on| {
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| {
                controller.cancel_recording();
                controller.set_shell_enabled(ShellAction::WindowSwitcher, on);
            });
        }
    });
    let weak = Rc::downgrade(app);
    state.on_open(move || {
        if let Some(app) = weak.upgrade() {
            app.open_switcher();
        }
    });
}

pub(crate) fn refresh(window: &MainWindow, settings: &Settings) {
    window
        .global::<QuickSwitchState>()
        .set_enabled(settings.window_switcher.enabled);
}
