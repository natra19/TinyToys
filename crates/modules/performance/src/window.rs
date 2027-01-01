//! The Performance window: what it holds, what comes back from the engine and what the module
//! asks of it. Keys and clicks are in `input`, ending processes in `ending`. Everything outside
//! the window is behind [`Engine`](crate::engine::Engine).

mod actions;
mod connections;
mod content;
mod details;
mod ending;
mod figures;
mod file_users;
mod find;
mod flow;
mod freeze;
mod heat;
mod history;
mod input;
mod menu;
mod native;
mod performance;
mod processes;
mod render;
mod selection;
mod setup;
mod system;
mod wiring;

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod render_tests;
#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use slint::{ComponentHandle, VecModel};
use tt_core::Appearance;
use tt_core::Hotkey;
use tt_core::perf::{Demand, ProcessDetails, ProcessIdentity, Reading};
use tt_core::settings::{Performance as Stored, PerformanceTab, UpdateSeconds};
use tt_ui::{apply_theme, release_modifiers};

use self::actions::Protection;
use self::find::{Finding, Wanted};
use self::flow::Flow;
use self::freeze::Freeze;
pub(crate) use self::history::source::{Archive, HistoryEvent, Live as LiveArchive};
use self::native::Native;
use self::performance::Performance;
use self::processes::Processes;
use self::render::details_of;
use crate::connections::ConnectionList;
use crate::demand::{ViewState, WindowState, demand_for, interval};
use crate::engine::{Blocked, Event, Services};
use crate::file_users::Panel;
use crate::list::RowId;
use crate::rules::{PROCESS_GONE, change_failed};
use crate::ui::{FileRow, PerfWindow, Tokens};

/// The open window. Dropping it closes and destroys it, with all process and history data.
pub(crate) struct OpenWindow {
    inner: Rc<Inner>,
    /// The size asked for when it opened.
    wanted: (u16, u16),
}

struct State {
    protection: Protection,
    view: ViewState,
    seconds: UpdateSeconds,
    watched: Option<(Demand, UpdateSeconds)>,
    procs: Processes,
    perf: Performance,
    system: system::System,
    flow: Flow,
    /// The row the last menu was for: it closes before its item is picked.
    menu_row: Option<RowId>,
    details_open: bool,
    details: Option<(ProcessIdentity, Reading<ProcessDetails>)>,
    /// Copy this process's command line when its details arrive.
    copy_command: Option<ProcessIdentity>,
    /// Which tabs were shown, to retry failed sources when one is opened again.
    seen: Vec<PerformanceTab>,
    freeze: Freeze,
    conns: ConnectionList,
    conn_rows: Rc<connections::Rows>,
    /// The "Who is using this file" panel, while open.
    files: Option<Panel>,
    /// Files of a drop that is still arriving.
    dropped: Vec<PathBuf>,
    finding: Finding,
    history: history::View,
    /// A process to select when a list has it.
    wanted: Option<Wanted>,
    /// The overlay toggle's shortcut, shown in its tooltip; the state itself is the module's.
    overlay_hotkey: Option<Hotkey>,
}

struct Inner {
    me: Weak<Inner>,
    ui: PerfWindow,
    services: Services,
    native: Native,
    state: RefCell<State>,
    toasts: Cell<i32>,
    models: render::Models,
    file_rows: Rc<VecModel<FileRow>>,
    /// The countdown of Find window.
    find_timer: slint::Timer,
}

/// The side to remember of a closing window: a size the screen forced on it does not replace
/// the one asked for.
fn kept(now: u16, placed: Option<u16>, wanted: u16) -> u16 {
    match placed {
        Some(placed) if placed < wanted && now.abs_diff(placed) <= 1 => wanted,
        _ => now,
    }
}

impl OpenWindow {
    pub(crate) fn open(
        services: Services,
        stored: &Stored,
        appearance: &Appearance,
    ) -> Result<Self, slint::PlatformError> {
        let native = Native::default();
        native.remember_focus();
        let ui = PerfWindow::new()?;
        apply_theme!(&ui, appearance);
        let seconds = stored.update_seconds;
        let tab = stored.last_tab;
        let state = State {
            protection: Protection::of_this_pc(),
            view: ViewState {
                window: WindowState::Open,
                tab,
                firmware_zones: stored.firmware_thermal_zones,
                vendor_disks: stored.vendor_disk_queries,
                ..ViewState::default()
            },
            seconds,
            watched: None,
            procs: Processes::new(stored.group_by_app),
            perf: Performance::new(interval(seconds)),
            system: system::System::default(),
            flow: Flow::default(),
            menu_row: None,
            details_open: false,
            details: None,
            copy_command: None,
            seen: vec![tab],
            freeze: Freeze::default(),
            conns: ConnectionList::default(),
            conn_rows: Rc::default(),
            files: None,
            dropped: Vec::new(),
            finding: Finding::Idle,
            history: history::View::default(),
            wanted: None,
            overlay_hotkey: None,
        };
        let inner = Rc::new_cyclic(|me| Inner {
            me: me.clone(),
            ui,
            services,
            native,
            state: RefCell::new(state),
            toasts: Cell::new(0),
            models: render::Models::default(),
            file_rows: Rc::default(),
            find_timer: slint::Timer::default(),
        });
        let classes = inner.services.engine.core_classes();
        inner.state.borrow_mut().perf.classes = classes;
        inner
            .services
            .engine
            .allow_vendor_disks(stored.vendor_disk_queries);
        inner.connect_models();
        inner.wire();
        inner.start(stored);
        inner.ui.show()?;
        let size = (stored.window_width, stored.window_height);
        inner.native.present(&inner.ui, size, appearance.dark);
        inner.take_keyboard();
        Ok(Self {
            inner,
            wanted: size,
        })
    }

    pub(crate) fn event(&self, event: Event) {
        self.inner.event(event);
    }

    /// Where the History view reads from.
    pub(crate) fn attach_history(&self, archive: Rc<dyn Archive>) {
        self.inner.set_archive(archive);
    }

    pub(crate) fn history_event(&self, event: HistoryEvent) {
        self.inner.history_event(event);
    }

    pub(crate) fn bring_forward(&self) {
        let window = self.inner.ui.window();
        window.set_minimized(false);
        self.inner.minimized(false);
        native::activate(window);
    }

    pub(crate) fn is_focused(&self) -> bool {
        native::has_keyboard(self.inner.ui.window())
    }

    pub(crate) fn appearance_changed(&self, appearance: &Appearance) {
        apply_theme!(&self.inner.ui, appearance);
        native::title_theme(self.inner.ui.window(), appearance.dark);
        self.inner.render();
    }

    pub(crate) fn settings_changed(&self, stored: &Stored) {
        self.inner.settings_changed(stored);
    }

    /// A new window: whether this build has the overlay, whether it is on, and its toggle's
    /// shortcut for the tooltip. The module tells the window, which only displays it.
    pub(crate) fn overlay_started(&self, present: bool, on: bool, hotkey: Option<Hotkey>) {
        self.inner.overlay_started(present, on, hotkey);
    }

    /// The overlay was turned on or off by whoever changed it; the toggle follows.
    pub(crate) fn overlay_shown(&self, on: bool) {
        self.inner.overlay_shown(on);
    }

    /// The size to remember, in logical pixels; `None` while maximized or minimized.
    pub(crate) fn size(&self) -> Option<(u16, u16)> {
        let window = self.inner.ui.window();
        if window.is_maximized() || window.is_minimized() {
            return None;
        }
        let size = window.size().to_logical(window.scale_factor());
        let side = |value: f32, least: u16| (value.round() as u16).max(least);
        let width = side(size.width, *Stored::WINDOW_WIDTH.start());
        let height = side(size.height, *Stored::WINDOW_HEIGHT.start());
        let placed = self.inner.native.placed();
        Some((
            kept(width, placed.map(|p| p.0), self.wanted.0),
            kept(height, placed.map(|p| p.1), self.wanted.1),
        ))
    }
}

impl Drop for OpenWindow {
    fn drop(&mut self) {
        let inner = &self.inner;
        if let Some(request) = inner.state.borrow_mut().flow.drop_end() {
            inner.services.engine.cancel_end(request);
        }
        let seconds = inner.state.borrow().seconds;
        inner
            .services
            .engine
            .watch(Demand::default(), interval(seconds));
        let had_keyboard = native::has_keyboard(inner.ui.window());
        release_modifiers(inner.ui.window());
        if let Err(error) = inner.ui.hide() {
            tracing::warn!(%error, "Performance not hidden");
        }
        // closed by a focus change: the keyboard stays where the user put it
        if had_keyboard {
            inner.native.return_focus();
        }
    }
}

impl Inner {
    /// Tells the engine what to read, if that changed.
    fn apply_demand(&self) {
        let wanted = {
            let mut state = self.state.borrow_mut();
            state.view.selected = state.perf.selected;
            let wanted = (demand_for(state.view), state.seconds);
            if state.watched == Some(wanted) {
                return;
            }
            state.watched = Some(wanted);
            wanted
        };
        self.services.engine.watch(wanted.0, interval(wanted.1));
    }

    fn event(&self, event: Event) {
        match event {
            Event::Sample(sample) => self.sample(sample),
            Event::Details(identity, details) => self.details_read(identity, details),
            Event::Icon(path, icon) => {
                self.state.borrow_mut().procs.icons.insert(path, icon);
                self.render();
            }
            Event::EndReady(request, targets) => self.end_ready(request, targets),
            Event::EndBlocked(request, blocked) => self.end_blocked(request, blocked),
            Event::Ended {
                request,
                ended,
                not_ended,
            } => self.ended(request, ended, not_ended),
            Event::Changed(identity, result) => self.changed(identity, result),
            Event::Copied(done) => self.copied(done),
            Event::Section(generation, id, result) => self.section_read(generation, id, result),
            Event::FileChosen(chosen) => self.file_chosen(chosen),
            Event::FileUsers(check, result) => self.file_users_answered(check, result),
        }
        self.keep_keyboard();
    }

    fn details_read(&self, identity: ProcessIdentity, details: Reading<ProcessDetails>) {
        let copy = {
            let mut state = self.state.borrow_mut();
            let copy = (state.copy_command == Some(identity)).then(|| {
                state.copy_command = None;
                details
                    .as_ref()
                    .map_err(|why| *why)
                    .and_then(|d| d.command_line.clone())
            });
            state.details = Some((identity, details));
            copy
        };
        match copy {
            Some(Ok(line)) => self.services.engine.copy(line),
            Some(Err(why)) => self.toast(&why.message()),
            None => {}
        }
        self.render();
    }

    fn changed(&self, identity: ProcessIdentity, result: Result<(), Blocked>) {
        match result {
            Ok(()) => {
                self.services.engine.read_details(identity);
                self.services.engine.sample_now();
            }
            Err(Blocked::Gone) => self.toast(PROCESS_GONE),
            Err(_) => {
                let name = self.state.borrow().procs.names_of(identity);
                let name = name.map_or_else(|| "the process".to_owned(), |n| n.0);
                self.toast(&change_failed(&name));
            }
        }
    }

    fn settings_changed(&self, stored: &Stored) {
        let disks_changed = {
            let mut state = self.state.borrow_mut();
            let changed = state.view.vendor_disks != stored.vendor_disk_queries;
            state.view.vendor_disks = stored.vendor_disk_queries;
            state.seconds = stored.update_seconds;
            state.view.firmware_zones = stored.firmware_thermal_zones;
            state.perf.set_interval(interval(stored.update_seconds));
            state.procs.chosen.set_group_by_app(stored.group_by_app);
            state.overlay_hotkey = stored.overlay.toggle_hotkey;
            changed
        };
        if disks_changed {
            self.vendor_disks_changed(stored.vendor_disk_queries);
        }
        self.show_settings();
        self.overlay_hint();
        self.apply_demand();
        self.render();
    }

    fn minimized(&self, minimized: bool) {
        if minimized {
            self.drag_lost();
            self.change_freeze(Freeze::release);
        }
        let window = if minimized {
            WindowState::Minimized
        } else {
            WindowState::Open
        };
        {
            let mut state = self.state.borrow_mut();
            if state.view.window == window {
                return;
            }
            state.view.window = window;
        }
        self.apply_demand();
        // what was written meanwhile
        if !minimized {
            self.history_refresh();
        }
    }

    fn toast(&self, text: &str) {
        self.toasts.set(self.toasts.get().wrapping_add(1));
        self.ui.set_toast(text.into());
        self.ui.set_toast_serial(self.toasts.get());
    }

    /// Writes one value of `[performance]`.
    fn remember(&self, edit: impl FnOnce(&mut Stored) + 'static) {
        self.services
            .context
            .edit_settings(move |settings| edit(&mut settings.performance));
    }
}

fn tab_index(tab: PerformanceTab) -> i32 {
    match tab {
        PerformanceTab::Processes => 0,
        PerformanceTab::Performance => 1,
        PerformanceTab::System => 2,
        PerformanceTab::Connections => 3,
    }
}
