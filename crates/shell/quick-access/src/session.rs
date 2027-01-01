//! One opening of the popup, from the key press to the close.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use slint::{ComponentHandle, Timer};
use tt_core::quick_access::{
    Board, FileAction, Loaded, RAIL_WIDTH, ReadOnly, Style, place_popup, popup_height, popup_width,
    text,
};
use tt_ui::{ToolWindow, apply_theme, create_tool_window, release_modifiers};

#[cfg(test)]
use crate::app::OpenOutcome;
use crate::app::{Inner, WarmWindow};
use crate::desktop::{FocusTarget, Screen, Signal};
use crate::state::{State, Tools};
use crate::store::{FileStamp, Store};
use crate::ui::{CardData, DragData, FolderData, MenuData, NameData, Pk, Qa, QuickWindow, Tokens};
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
    warm: Rc<WarmWindow>,
    ui: QuickWindow,
    pressed_at: Instant,
    screen: Screen,
    previous: Option<Rc<dyn FocusTarget>>,
    /// Empty until the layout is read.
    state: RefCell<Option<State>>,
    /// Letters typed before the layout finished loading on a cold open.
    pending_keys: RefCell<String>,
    /// Board from a failed write in this opening, kept for retry on close.
    failed_save: RefCell<Option<Board>>,
    /// `(read_only, copy_to_bad, existed)` of the loaded store.
    store_meta: Cell<(bool, bool, bool)>,
    read_only: Cell<Option<ReadOnly>>,
    /// The popup's native window, 0 until realized.
    handle: Cell<isize>,
    /// True once this opening has received initial focus and read the running window list.
    focused: Cell<bool>,
    #[cfg(test)]
    focused_at: Cell<Option<Instant>>,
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
    hover_ready_timer: Timer,
    /// Import from Start as soon as the layout is there.
    import_asked: Cell<bool>,
}

impl Session {
    pub(crate) fn open(
        inner: &Rc<Inner>,
        pressed_at: Instant,
    ) -> Result<Rc<Self>, slint::PlatformError> {
        let t0 = Instant::now();
        let screen = inner
            .desktop
            .screen()
            .ok_or_else(|| slint::PlatformError::Other("no monitor".into()))?;
        // before any window of ours can take its place
        let previous = inner.desktop.foreground();
        let (warm, reused) = match inner.take_warm() {
            Some(warm) => (warm, true),
            None => {
                let ui = create_tool_window(ToolWindow::Active, QuickWindow::new)?;
                let view = View::new(&ui);
                (
                    Rc::new(WarmWindow {
                        ui,
                        view,
                        handle: Cell::new(0),
                    }),
                    false,
                )
            }
        };
        Self::reset_warm_ui(&warm);
        apply_theme!(&warm.ui, &inner.host.appearance());
        let qa = warm.ui.global::<Qa>();
        qa.set_motion(inner.desktop.animations_enabled());
        qa.set_shown(true);
        let ui = warm.ui.clone_strong();
        let handle = warm.handle.get();
        let session = Rc::new_cyclic(|this| Session {
            id: inner.next_serial(),
            this: this.clone(),
            inner: Rc::downgrade(inner),
            warm,
            ui,
            pressed_at,
            screen,
            previous,
            state: RefCell::default(),
            pending_keys: RefCell::default(),
            failed_save: RefCell::default(),
            store_meta: Cell::new((false, false, false)),
            read_only: Cell::new(None),
            handle: Cell::new(handle),
            focused: Cell::new(false),
            #[cfg(test)]
            focused_at: Cell::new(None),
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
            hover_ready_timer: Timer::default(),
            import_asked: Cell::new(false),
        });
        session.wire();
        tracing::debug!(
            warm = reused,
            window_us = t0.elapsed().as_micros() as u64,
            "Quick Access window prepared"
        );
        Ok(session)
    }

    /// Resets every UI property and model tracker so a reused warm window starts clean and
    /// holds no active rail/popup timers while hidden.
    pub(crate) fn reset_warm_ui(warm: &WarmWindow) {
        warm.view.reset();
        warm.ui.invoke_clear_chrome();
        let qa = warm.ui.global::<Qa>();
        qa.set_shown(false);
        qa.set_hover_ready(false);
        qa.set_view(0);
        qa.set_searching(false);
        qa.set_tiled(true);
        qa.set_scroll(0.0);
        qa.set_folder_scroll(0.0);
        qa.set_list_scroll(0.0);
        qa.set_mark_shown(false);
        qa.set_rail_selected(false);
        qa.set_pulse_id("".into());
        qa.set_hint("".into());
        qa.set_status("".into());
        qa.set_undo_shown(false);
        qa.set_count("".into());
        qa.set_edit_blocked("".into());
        qa.set_empty_title("".into());
        qa.set_empty_body("".into());
        qa.set_empty_invite(false);
        qa.set_empty_action("".into());
        qa.set_error("".into());
        qa.set_error_dismissable(false);
        qa.set_folder(FolderData::default());
        qa.set_menu(MenuData::default());
        qa.set_drag(DragData::default());
        qa.set_name(NameData::default());
        qa.set_name_text("".into());
        qa.set_card(CardData::default());
        let pk = warm.ui.global::<Pk>();
        pk.set_shown(false);
        pk.set_status("".into());
        pk.set_nothing("".into());
        pk.set_nothing_body("".into());
    }

    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    #[cfg(test)]
    pub(crate) fn ui(&self) -> &QuickWindow {
        &self.ui
    }

    #[cfg(test)]
    pub(crate) fn native_window(&self) -> isize {
        self.handle.get()
    }

    #[cfg(test)]
    pub(crate) fn focused_at(&self) -> Option<Instant> {
        self.focused_at.get()
    }

    /// Shows the cached layout immediately when available (checking for hand edits on a worker),
    /// otherwise reads the layout on a worker; [`loaded`](Self::loaded) follows.
    pub(crate) fn load(&self) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        let folder = inner.host.data_dir();
        if let Some(cached) = inner.cached.borrow().clone() {
            let store = Store::from_cached(
                &folder,
                cached.read_only.is_some(),
                cached.copy_to_bad,
                cached.existed,
            );
            let loaded = Loaded {
                board: Some(cached.board),
                action: FileAction::Keep,
                read_only: cached.read_only,
                first_run: false,
                notice: None,
            };
            self.loaded(store, loaded, true);
            if !inner.has_save_in_flight() {
                self.verify_cached_stamp(&inner, folder, cached.stamp, cached.rev);
            }
            return;
        }
        let relay = inner.relay();
        let id = self.id;
        let rev = inner.save_rev();
        let started = Instant::now();
        inner.desktop.spawn(Box::new(move || {
            let (store, loaded, stamp) = Store::open_with_stamp(&folder);
            let read_us = started.elapsed().as_micros() as u64;
            relay(Box::new(move |inner| {
                tracing::debug!(read_us, cached = false, "Quick Access layout read");
                if !inner.has_save_in_flight() && inner.save_rev() == rev {
                    inner.update_cached(&loaded, &store, stamp);
                }
                if let Some(session) = inner.session_of(id) {
                    session.loaded(store, loaded, false);
                }
            }));
        }));
    }

    /// Checks on a worker whether `quick-access.toml` changed on disk since it was cached;
    /// reloads into the open popup only when the file's mtime or size changed and no save ran.
    fn verify_cached_stamp(
        &self,
        inner: &Inner,
        folder: std::path::PathBuf,
        expected: Option<FileStamp>,
        expected_rev: u64,
    ) {
        let relay = inner.relay();
        let stopped = self.stopped.clone();
        let id = self.id;
        inner.desktop.spawn(Box::new(move || {
            if stopped.load(Ordering::Relaxed) {
                return;
            }
            if Store::stamp(&folder) == expected {
                return;
            }
            let (store, loaded, stamp) = Store::open_with_stamp(&folder);
            if stopped.load(Ordering::Relaxed) {
                return;
            }
            relay(Box::new(move |inner| {
                if inner.has_save_in_flight() || inner.save_rev() != expected_rev {
                    return;
                }
                inner.update_cached(&loaded, &store, stamp);
                if let Some(session) = inner.session_of(id) {
                    session.reloaded(inner, store, loaded);
                }
            }));
        }));
    }

    /// Builds the board, sizes and places the window and shows it.
    fn loaded(&self, store: Store, loaded: Loaded, cached: bool) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        let t_model = Instant::now();
        if let Some(notice) = loaded.notice {
            inner.host.notice(notice.to_owned());
        }
        if loaded.first_run {
            inner.start_import();
        }
        self.apply(&inner, store, loaded);
        let early = std::mem::take(&mut *self.pending_keys.borrow_mut());
        if !early.is_empty() {
            self.ui.invoke_set_filter(early.as_str().into());
            if let Some(state) = self.state.borrow_mut().as_mut() {
                state.set_query(&early);
            }
            if !early.trim().is_empty() {
                self.read_directory();
            }
        }
        let place = self.place();
        self.render();
        let model_us = t_model.elapsed().as_micros() as u64;
        if let Err(error) = self.show(&inner, place) {
            tracing::warn!(%error, "Quick Access not shown");
            inner.host.notice(text::OPEN_FAILED.to_owned());
            #[cfg(test)]
            inner.notify_open_settled(self.id, OpenOutcome::NoFocus);
            return self.close(Close::Keep);
        }
        tracing::debug!(
            cached,
            model_us,
            ms = self.pressed_at.elapsed().as_millis() as u64,
            scale = self.screen.scale,
            "Quick Access opened"
        );
        self.check_targets();
        self.import_if_asked();
    }

    /// Takes a layout that was read as what the popup shows.
    fn apply(&self, inner: &Inner, store: Store, loaded: Loaded) {
        self.store_meta.set((
            loaded.read_only.is_some(),
            store.copy_to_bad(),
            store.existed(),
        ));
        inner.set_store(store);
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
        let (relay, id, rev) = (inner.relay(), self.id, inner.save_rev());
        inner.desktop.spawn(Box::new(move || {
            let (store, loaded, stamp) = Store::open_with_stamp(&folder);
            relay(Box::new(move |inner| {
                if inner.has_save_in_flight() || inner.save_rev() != rev {
                    return;
                }
                inner.update_cached(&loaded, &store, stamp);
                if let Some(session) = inner.session_of(id) {
                    session.reloaded(inner, store, loaded);
                }
            }));
        }));
    }

    fn reloaded(&self, inner: &Inner, store: Store, loaded: Loaded) {
        let typed = self.state.borrow().as_ref().map(|s| s.query.clone());
        self.apply(inner, store, loaded);
        if let Some(state) = self.state.borrow_mut().as_mut() {
            state.importing = false;
            state.set_query(&typed.unwrap_or_default());
        }
        let place = self.place();
        let handle = self.handle.get();
        if handle != 0 {
            inner.desktop.resize(handle, place);
        }
        self.render();
        self.check_targets();
        self.read_windows(handle);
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
        // Focus the filter before presenting so the very first key event lands there.
        self.ui.invoke_focus_filter();
        inner
            .desktop
            .present(&self.ui, place, self.handle.get(), signal)?;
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
                self.warm.handle.set(handle);
                self.handle.set(handle);
                if !self.focused.replace(true) {
                    self.ui.invoke_focus_filter();
                    self.read_windows(handle);
                    let this = self.this.clone();
                    self.hover_ready_timer.start(
                        slint::TimerMode::SingleShot,
                        std::time::Duration::ZERO,
                        move || {
                            if let Some(session) = this.upgrade()
                                && !session.closed.get()
                            {
                                session.ui.global::<Qa>().set_hover_ready(true);
                            }
                        },
                    );
                    #[cfg(test)]
                    {
                        let now = Instant::now();
                        self.focused_at.set(Some(now));
                        inner.notify_open_settled(self.id, OpenOutcome::Focused(now));
                    }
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
                #[cfg(test)]
                inner.notify_open_settled(self.id, OpenOutcome::NoFocus);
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

    /// Hides the window and parks it warm for the next opening.
    pub(crate) fn close(&self, how: Close) {
        if !self.closed.get() {
            self.commit_name();
        }
        if self.closed.replace(true) {
            return;
        }
        self.stopped.store(true, Ordering::Relaxed);
        self.stop_apps();
        self.message_timer.stop();
        self.scroll_timer.stop();
        self.hover_ready_timer.stop();
        // Stop rail timer immediately so nothing ticks while closing or hidden.
        let qa = self.ui.global::<Qa>();
        qa.set_shown(false);
        qa.set_hover_ready(false);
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

    /// Fades for 80 ms when motion is on, then hides and parks the warm window. The session is
    /// forgotten at once, and a new opening cancels the fade immediately.
    fn fade_out(&self) {
        let handle = self.handle.get();
        let Some(inner) = self.inner.upgrade() else {
            return self.abandon();
        };
        let motion = self.ui.global::<Qa>().get_motion();
        let owned = inner.forget(self.id);
        if motion && handle != 0 && inner.enabled.get() {
            inner.start_fade(self.warm.clone(), handle);
            if let Some(session) = owned.or_else(|| self.this.upgrade()) {
                Timer::single_shot(std::time::Duration::ZERO, move || drop(session));
            }
            return;
        }
        Self::reset_warm_ui(&self.warm);
        inner.desktop.hide_window(&self.ui, handle);
        inner.park_warm(self.warm.clone());
        if let Some(session) = owned.or_else(|| self.this.upgrade()) {
            Timer::single_shot(std::time::Duration::ZERO, move || drop(session));
        }
    }

    /// Takes the window off the screen and drops it without parking it warm (used on panic or
    /// when Quick Access is turned off).
    pub(crate) fn abandon(&self) {
        self.closed.set(true);
        self.stopped.store(true, Ordering::Relaxed);
        self.message_timer.stop();
        self.scroll_timer.stop();
        self.hover_ready_timer.stop();
        let qa = self.ui.global::<Qa>();
        qa.set_shown(false);
        qa.set_hover_ready(false);
        if let Some(inner) = self.inner.upgrade() {
            inner.desktop.hide_window(&self.ui, self.handle.get());
            let owned = inner.forget(self.id);
            if let Some(session) = owned.or_else(|| self.this.upgrade()) {
                Timer::single_shot(std::time::Duration::ZERO, move || drop(session));
            }
        } else if let Err(error) = self.ui.hide() {
            tracing::warn!(%error, "popup not hidden");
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
        self.warm.view.render(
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
