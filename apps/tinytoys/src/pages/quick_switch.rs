//! Data and callbacks of `ui/pages/quick-switch.slint`.

use std::rc::Rc;

use slint::ComponentHandle;
use tt_core::Settings;
use tt_core::settings::SwitcherLayout;

use crate::app::App;
use crate::shell::ShellAction;
use crate::ui::{MainWindow, QuickSwitchState};

fn layout_index(layout: SwitcherLayout) -> i32 {
    match layout {
        SwitcherLayout::List => 0,
        SwitcherLayout::Thumbnails => 1,
        SwitcherLayout::Compact => 2,
        SwitcherLayout::Columns => 3,
    }
}

fn layout_from_index(index: i32) -> SwitcherLayout {
    match index {
        1 => SwitcherLayout::Thumbnails,
        2 => SwitcherLayout::Compact,
        3 => SwitcherLayout::Columns,
        _ => SwitcherLayout::List,
    }
}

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
    state.on_set_layout(move |index| {
        let layout = layout_from_index(index);
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| {
                controller.cancel_recording();
                controller.edit(|settings| settings.window_switcher.layout = layout);
            });
        }
    });
    let weak = Rc::downgrade(app);
    state.on_set_show_tabs(move |show_tabs| {
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| {
                controller.cancel_recording();
                controller.edit(|settings| settings.window_switcher.show_tabs = show_tabs);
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
    let state = window.global::<QuickSwitchState>();
    state.set_enabled(settings.window_switcher.enabled);
    state.set_layout(layout_index(settings.window_switcher.layout));
    state.set_show_tabs(settings.window_switcher.show_tabs);
}
