//! One opening of the popup, from the key press to the close.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Timer};
use tt_core::quick_access::{
    Loaded, RAIL_WIDTH, ReadOnly, Style, place_popup, popup_height, popup_width, text,
};
use tt_ui::{ToolWindow, apply_theme, create_tool_window, release_modifiers};

use crate::app::Inner;
use crate::desktop::{Desktop, FocusTarget, Screen, Signal};
use crate::state::{State, Tools};
use crate::store::Store;
use crate::ui::{Qa, QuickWindow, Tokens};
use crate::view::View;

mod apps;
mod drag;
mod edit;
mod import;
mod input;
mod menu;
mod open;
mod picker;
mod work;

pub(crate) use edit::Saving;

const FADE_STEPS: u8 = 5;
const FADE_STEP: Duration = Duration::from_millis(16);

/// One step of the closing fade; the last one takes the window down.
fn fade(desktop: Rc<dyn Desktop>, session: Rc<Session>, handle: isize, step: u8) {
    if step >= FADE_STEPS {
        return session.abandon();
    }
    let left = u16::from(FADE_STEPS - step) * 255 / u16::from(FADE_STEPS);
    desktop.set_alpha(handle, u8::try_from(left).unwrap_or(u8::MAX));
    Timer::single_shot(FADE_STEP, move || fade(desktop, session, handle, step + 1));
}

/// Whether closing gives the focus back to the window that was in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Close {
    Restore,
    Keep,
}

pub(crate) struct Session {
    id: u64,
    this: Weak<Session>,
    inner: Weak<Inner>,
    ui: QuickWindow,
    pressed_at: Instant,
    screen: Screen,
    previous: Option<Rc<dyn FocusTarget>>,
    /// Empty until the layout is read.
    state: RefCell<Option<State>>,
    view: View,
    saving: Saving,
    read_only: Cell<Option<ReadOnly>>,
    /// The popup's native window, 0 until it has the keyboard.
    handle: Cell<isize>,
    closed: Cell<bool>,
    /// Tells the workers to stop.
    stopped: Arc<AtomicBool>,
    /// The launch that was asked for and has not answered.
    launching: RefCell<Option<open::Launch>>,
    /// A Windows dialog is up, and how to close it.
    dialog: RefCell<Option<Box<dyn Fn()>>>,
    /// The popup is giving the focus away on purpose.
    leaving: Cell<bool>,
    /// Stops the worker that reads the apps for the picker.
    apps_stopped: RefCell<Arc<AtomicBool>>,
    /// The icons of All apps still to load.
    listed: RefCell<work::IconQueue>,
    /// The bars at the bottom.
    error: RefCell<String>,
    message: RefCell<String>,
    message_timer: Timer,
    scroll_timer: Timer,
    /// Import from Start as soon as the layout is there.
    import_asked: Cell<bool>,
    opened_timer: Timer,
}

impl Session {
    pub(crate) fn open(
        inner: &Rc<Inner>,
        pressed_at: Instant,
    ) -> Result<Rc<Self>, slint::PlatformError> {
        let screen = inner
            .desktop
            .screen()
            .ok_or_else(|| slint::PlatformError::Other("no monitor".into()))?;
        // before any window of ours can take its place
        let previous = inner.desktop.foreground();
        let ui = create_tool_window(ToolWindow::Active, QuickWindow::new)?;
        apply_theme!(&ui, &inner.host.appearance());
        ui.global::<Qa>()
            .set_motion(inner.desktop.animations_enabled());
        let view = View::new(&ui);
        let session = Rc::new_cyclic(|this| Session {
            id: inner.next_serial(),
            this: this.clone(),
            inner: Rc::downgrade(inner),
            ui,
            pressed_at,
            screen,
            previous,
            state: RefCell::default(),
            view,
            saving: Saving::default(),
            read_only: Cell::new(None),
            handle: Cell::new(0),
            closed: Cell::new(false),
            stopped: Arc::default(),
            launching: RefCell::default(),
            dialog: RefCell::default(),
            leaving: Cell::new(false),
            apps_stopped: RefCell::default(),
            listed: RefCell::default(),
            error: RefCell::default(),
            message: RefCell::default(),
            message_timer: Timer::default(),
            scroll_timer: Timer::default(),
            import_asked: Cell::new(false),
            opened_timer: Timer::default(),
        });
        session.wire();
        Ok(session)
    }

    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    #[cfg(test)]
    pub(crate) fn ui(&self) -> &QuickWindow {
        &self.ui
    }

    /// Reads the layout on a worker; [`loaded`](Self::loaded) follows.
    pub(crate) fn load(&self) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        let folder = inner.host.data_dir();
        let relay = inner.relay();
        let id = self.id;
        inner.desktop.spawn(Box::new(move || {
            let (store, loaded) = Store::open(&folder);
            let store = Arc::new(Mutex::new(store));
            relay(Box::new(move |inner| {
                if let Some(session) = inner.session_of(id) {
                    session.loaded(store, loaded);
                }
            }));
        }));
    }

    /// Builds the board, sizes and places the window and shows it.
    fn loaded(&self, store: Arc<Mutex<Store>>, loaded: Loaded) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        if let Some(notice) = loaded.notice {
            inner.host.notice(notice.to_owned());
        }
        if loaded.first_run {
            inner.start_import();
        }
        self.apply(&inner, store, loaded);
        let place = self.place();
        self.render();
        if let Err(error) = self.show(&inner, place) {
            tracing::warn!(%error, "Quick Access not shown");
            inner.host.notice(text::OPEN_FAILED.to_owned());
            return self.close(Close::Keep);
        }
        tracing::info!(
            ms = self.pressed_at.elapsed().as_millis() as u64,
            "Quick Access opened"
        );
        self.check_targets();
        self.import_if_asked();
    }

    /// Takes a layout that was read as what the popup shows.
    fn apply(&self, inner: &Inner, store: Arc<Mutex<Store>>, loaded: Loaded) {
        self.saving.set_store(store);
        self.read_only.set(loaded.read_only);
        let tools: Tools = tt_core::ModuleId::ALL
            .iter()
            .map(|module| (*module, inner.host.tool_state(*module)))
            .collect();
        let board = loaded.board.unwrap_or_default();
        let shell = inner.desktop.shell();
        let mut state = State::new(board, tools, inner.host.show_tools(), |name| {
            shell.known_folder(name)
        });
        state.recent_on = inner.host.recent_enabled();
        inner.recent_on.set(state.recent_on);
        state.importing = loaded.first_run && inner.importing.get();
        *self.state.borrow_mut() = Some(state);
        if let Some(read_only) = loaded.read_only {
            read_only.message().clone_into(&mut self.error.borrow_mut());
        }
    }

    /// The first import is done: reads the layout again into the open popup.
    pub(crate) fn reload(&self) {
        let waiting = self.state.borrow().as_ref().is_some_and(|s| s.importing);
        let Some(inner) = self.inner.upgrade().filter(|_| waiting) else {
            return;
        };
        let folder = inner.host.data_dir();
        let (relay, id) = (inner.relay(), self.id);
        inner.desktop.spawn(Box::new(move || {
            let (store, loaded) = Store::open(&folder);
            let store = Arc::new(Mutex::new(store));
            relay(Box::new(move |inner| {
                if let Some(session) = inner.session_of(id) {
                    session.reloaded(inner, store, loaded);
                }
            }));
        }));
    }

    fn reloaded(&self, inner: &Inner, store: Arc<Mutex<Store>>, loaded: Loaded) {
        let typed = self.state.borrow().as_ref().map(|s| s.query.clone());
        self.apply(inner, store, loaded);
        if let Some(state) = self.state.borrow_mut().as_mut() {
            state.importing = false;
            state.set_query(&typed.unwrap_or_default());
        }
        let place = self.place();
        inner.desktop.resize(self.handle.get(), place);
        self.render();
        self.check_targets();
        self.read_windows(self.handle.get());
        self.import_if_asked();
    }

    /// The window's rectangle, fixed from here on so that filtering does not resize it.
    fn place(&self) -> (i32, i32, i32, i32) {
        let screen = self.screen;
        let (left, top, right, bottom) = screen.work;
        let mut state = self.state.borrow_mut();
        let rail = state.as_ref().is_some_and(|state| state.show_tools);
        let style = state.as_ref().map_or(Style::Few, State::style);
        let metrics = style.metrics();
        let board = state.as_ref().map_or(0.0, State::board_height);
        let main = metrics.width + 2.0 * metrics.side;
        let width = popup_width(main, rail, right - left, screen.scale);
        let height = popup_height(
            style == Style::Few,
            metrics.top,
            board,
            bottom - top,
            screen.scale,
        );
        if let Some(state) = state.as_mut() {
            let side = if rail { RAIL_WIDTH } else { 0.0 };
            state.width = Some(width - side - 2.0 * metrics.side);
            state.height = height;
        }
        drop(state);
        let place = place_popup(screen.work, width, height, screen.scale);
        let qa = self.ui.global::<Qa>();
        qa.set_rail_shown(rail);
        qa.set_width(place.2 as f32 / screen.scale);
        qa.set_height(place.3 as f32 / screen.scale);
        place
    }

    fn show(
        &self,
        inner: &Rc<Inner>,
        place: (i32, i32, i32, i32),
    ) -> Result<(), slint::PlatformError> {
        let this = self.this.clone();
        let signal = Rc::new(move |signal| {
            if let Some(session) = this.upgrade() {
                session.contained(|| session.signalled(signal));
            }
        });
        inner.desktop.present(&self.ui, place, signal)?;
        self.ui.invoke_focus_filter();
        // the blocks rise once the window is there
        let weak = self.ui.as_weak();
        self.opened_timer.start(
            slint::TimerMode::SingleShot,
            std::time::Duration::from_millis(1),
            move || {
                if let Some(ui) = weak.upgrade() {
                    ui.global::<Qa>().set_opened(true);
                }
            },
        );
        Ok(())
    }

    fn signalled(&self, signal: Signal) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        if self.closed.get() {
            return;
        }
        match signal {
            Signal::Focused(handle) => {
                if self.handle.replace(handle) == 0 {
                    self.ui.invoke_focus_filter();
                    self.read_windows(handle);
                }
            }
            Signal::FocusLost => {
                // a dialog of ours has it, or the popup is handing it on
                if self.dialog.borrow().is_some() || self.leaving.get() {
                    return;
                }
                self.close(Close::Keep);
            }
            Signal::NoFocus => {
                inner.host.notice(text::OPEN_FAILED.to_owned());
                self.close(Close::Keep);
            }
        }
    }

    /// Runs one of the popup's callbacks; a panic closes the popup instead of the app.
    fn contained(&self, run: impl FnOnce()) {
        if let Some(inner) = self.inner.upgrade() {
            inner.contained(run);
        }
    }

    /// Hides the window and forgets the opening.
    pub(crate) fn close(&self, how: Close) {
        if !self.closed.get() {
            self.commit_name();
        }
        if self.closed.replace(true) {
            return;
        }
        self.stopped.store(true, Ordering::Relaxed);
        self.stop_apps();
        self.opened_timer.stop();
        self.message_timer.stop();
        self.scroll_timer.stop();
        if let Some(close_dialog) = self.dialog.borrow_mut().take() {
            close_dialog();
        }
        // a launch that is still pending reports to the app from now on
        self.launching.borrow_mut().take();
        self.retry_save();
        release_modifiers(self.ui.window());
        // while the popup is still in front, so that Windows allows it
        if how == Close::Restore
            && let Some(previous) = &self.previous
        {
            previous.activate();
        }
        self.fade_out();
    }

    /// Fades for 80 ms when motion is on. The popup is forgotten at once, so that it can be
    /// opened again meanwhile.
    fn fade_out(&self) {
        let handle = self.handle.get();
        let inner = self.inner.upgrade();
        let motion = self.ui.global::<Qa>().get_motion();
        let Some(inner) = inner.filter(|_| motion && handle != 0) else {
            return self.abandon();
        };
        let Some(session) = inner.forget(self.id) else {
            return self.abandon();
        };
        fade(inner.desktop.clone(), session, handle, 1);
    }

    /// Takes the window off the screen and drops the opening on a later turn: this may be
    /// running inside one of the window's own callbacks.
    pub(crate) fn abandon(&self) {
        self.closed.set(true);
        self.stopped.store(true, Ordering::Relaxed);
        if let Err(error) = self.ui.hide() {
            tracing::warn!(%error, "popup not hidden");
        }
        let owned = self.inner.upgrade().and_then(|inner| inner.forget(self.id));
        if let Some(session) = owned.or_else(|| self.this.upgrade()) {
            Timer::single_shot(std::time::Duration::ZERO, move || drop(session));
        }
    }

    /// Writes the state into the window.
    pub(crate) fn render(&self) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        let state = self.state.borrow();
        let Some(state) = state.as_ref() else {
            return;
        };
        let writable = self.read_only.get().is_none();
        self.view.render(
            &self.ui,
            state,
            &inner.icons.borrow(),
            self.screen.scale,
            writable,
        );
        self.promote_visible();
        let qa = self.ui.global::<Qa>();
        let blocked = self.read_only.get().map(ReadOnly::message);
        let blocked = blocked.or(state.importing.then_some(text::IMPORTING));
        qa.set_edit_blocked(blocked.unwrap_or_default().into());
        qa.set_error(self.error.borrow().as_str().into());
        let fixed = self.read_only.get().map(ReadOnly::message);
        qa.set_error_dismissable(fixed != Some(self.error.borrow().as_str()));
        let drag = state.drag_status();
        let status = if drag.is_empty() {
            self.message.borrow().clone()
        } else {
            drag
        };
        qa.set_status(status.into());
        qa.set_undo_shown(writable && state.editor.can_undo() && !state.dragging());
    }

    /// Changes the state without redrawing. Does nothing before the layout is read.
    fn change_quietly<T>(&self, run: impl FnOnce(&mut State) -> T) -> Option<T> {
        if self.closed.get() {
            return None;
        }
        // no borrow is held while Slint reacts
        self.state.borrow_mut().as_mut().map(run)
    }

    /// Changes the state and redraws.
    fn change<T>(&self, run: impl FnOnce(&mut State) -> T) -> Option<T> {
        let result = self.change_quietly(run);
        if result.is_some() {
            self.render();
        }
        result
    }
}
