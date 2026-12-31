//! The tray icon and its menu.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{ModelRc, SharedString, Timer, VecModel};
use tt_core::ModuleId;

use super::{App, later_on};
use crate::catalog::TOOLS;
use crate::controller::Controller;
use crate::registry::ModuleState;
use crate::system::SystemRegistrar;
use crate::ui::{AppTray, TrayEntry};

mod icons;
mod model;

use model::{Menu, Row};

pub(super) fn wire(app: &Rc<App>) {
    let weak = Rc::downgrade(app);
    app.tray.on_open(move || {
        if let Some(app) = weak.upgrade() {
            later_on(&app, |app| {
                // a left click while the switcher is held up ends it
                app.cancel_switcher();
                app.open_settings(None);
            });
        }
    });
    let weak = Rc::downgrade(app);
    app.tray.on_quit(move || {
        if let Some(app) = weak.upgrade() {
            later_on(&app, |app| app.request_quit());
        }
    });
    let weak = Rc::downgrade(app);
    app.tray.on_open_quick_access(move || {
        let at = Instant::now();
        forget_menu();
        if let Some(app) = weak.upgrade() {
            later_on(&app, move |app| {
                app.cancel_switcher();
                app.toggle_quick_access(at);
            });
        }
    });
    let weak = Rc::downgrade(app);
    wire_pick(&app.tray, move |module, action| {
        if let Some(app) = weak.upgrade() {
            later_on(&app, move |app| {
                app.change(move |controller| controller.run_action(module, &action));
            });
        }
    });
}

/// How often, and how long apart, the tray's window is looked for after the start.
const DECORATE_TRIES: u32 = 20;
const DECORATE_RETRY: Duration = Duration::from_millis(100);

/// Once the icon is there: its menu gets the pictures.
pub(super) fn decorate() {
    decorate_after(Duration::ZERO, DECORATE_TRIES);
}

/// Slint makes the tray's window in the event loop, which may come after the first timers.
fn decorate_after(wait: Duration, tries: u32) {
    Timer::single_shot(wait, move || {
        if icons::install() {
            return;
        }
        if tries > 1 {
            decorate_after(DECORATE_RETRY, tries - 1);
        } else {
            tracing::warn!("the tray menu has no icons");
        }
    });
}

fn wire_pick(tray: &AppTray, run: impl Fn(ModuleId, SharedString) + 'static) {
    tray.on_pick(move |tool: i32, action: SharedString| {
        forget_menu();
        let module = usize::try_from(tool).ok().and_then(|at| TOOLS.get(at));
        if let Some(module) = module {
            run(*module, action);
        }
    });
}

fn entry(row: &Row) -> TrayEntry {
    TrayEntry {
        tool: model::position(row.tool),
        action: row.action.as_str().into(),
        label: row.label.as_str().into(),
        enabled: row.enabled,
        checked: row.checked,
    }
}

fn entries(rows: impl Iterator<Item = TrayEntry>) -> ModelRc<TrayEntry> {
    ModelRc::new(VecModel::from(rows.collect::<Vec<_>>()))
}

/// How long after a menu was found open the tray looks again.
const MENU_RECHECK: Duration = Duration::from_millis(200);

#[derive(Default)]
struct Shown {
    menu: Option<Menu>,
    /// Waits for the menu to close.
    held: Option<Menu>,
}

thread_local! {
    static SHOWN: RefCell<Shown> = RefCell::default();
}

/// Slint flips the check mark of the entry that was picked, so the next update sets the menu
/// again even when nothing differs.
fn forget_menu() {
    SHOWN.with_borrow_mut(|shown| shown.menu = None);
}

/// Sets the menu when it differs, and never while it is open: Slint rebuilds it from new
/// models at once, and would take a click for the entry now in that place.
fn show(tray: &AppTray, menu: Menu, open: bool) {
    SHOWN.with_borrow_mut(|shown| {
        if shown.menu.as_ref() == Some(&menu) {
            shown.held = None;
        } else if open {
            if shown.held.replace(menu).is_none() {
                recheck(tray.as_weak());
            }
        } else {
            let quick = menu.quick.iter().map(|label| TrayEntry {
                tool: -1,
                action: model::OPEN_QUICK_ACCESS.into(),
                label: label.as_str().into(),
                enabled: true,
                checked: false,
            });
            tray.set_open_label(menu.open.as_str().into());
            tray.set_quick(entries(quick));
            tray.set_tools(entries(menu.tools.iter().map(entry)));
            tray.set_running(entries(menu.running.iter().map(entry)));
            shown.menu = Some(menu);
            shown.held = None;
        }
    });
}

/// Runs only while an update is held back.
fn recheck(tray: slint::Weak<AppTray>) {
    Timer::single_shot(MENU_RECHECK, move || {
        let (Some(tray), Some(menu)) = (
            tray.upgrade(),
            SHOWN.with_borrow_mut(|shown| shown.held.take()),
        ) else {
            return;
        };
        show(&tray, menu, tt_win::menu::is_open());
    });
}

pub(super) fn refresh(tray: &AppTray, controller: &mut Controller<SystemRegistrar>) {
    let offered = controller.registry.tray_items();
    let recording = model::is_recording(&offered);
    let awake = controller.registry.any_active();
    let menu = model::build(&model::State {
        quick_access: controller.settings().quick_access.enabled,
        awake,
        runs: &|module| controller.registry.state(module) == ModuleState::Running,
        offered: &offered,
        shortcut: &|action| controller.registered(action),
        windows_keys: controller.settings().screen_capture.use_windows_keys,
    });
    show(tray, menu, tt_win::menu::is_open());
    tray.set_awake(awake);
    tray.set_recording(recording);
    // a recording is said before anything another tool has to say
    let detail = if recording {
        controller.registry.tray_tooltip_of(ModuleId::ScreenCapture)
    } else {
        controller.registry.tray_tooltip()
    };
    tray.set_detail(detail.unwrap_or_default().into());
    tray.set_dark(crate::theme::taskbar_dark());
}

#[cfg(test)]
mod tests;
