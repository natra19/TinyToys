//! The entry points, and what outlives one opening: the first import, the icon cache and
//! launches that are still running.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Timer};
use tt_core::quick_access::{Board, Loaded, ReadOnly, text};
use tt_ui::{ToolWindow, apply_theme, create_tool_window};
use tt_win::shell_items::{Icon, LaunchFailure, ShellTarget};

use crate::desktop::{Desktop, System};
use crate::history::History;
use crate::host::Host;
use crate::import;
use crate::session::{Close, Session};
use crate::state::{State, Tools};
use crate::store::{FileStamp, Store};
use crate::ui::{Qa, QuickWindow, Tokens};
use crate::view::{Cache, MINI_ICON, PICKER_ICON, Picture, ROW_ICON, View, icon_px, slint_image};

/// How long after `prepare()` finishes before creating the hidden warm window.
const WARM_DELAY: Duration = Duration::from_millis(50);
const FADE_STEPS: u8 = 5;
const FADE_STEP: Duration = Duration::from_millis(16);

/// Reusable Slint window + view kept hidden between openings while Quick Access is on.
pub(crate) struct WarmWindow {
    pub(crate) ui: QuickWindow,
    pub(crate) view: View,
    /// Native HWND once realized; 0 until created.
    pub(crate) handle: Cell<isize>,
}

/// Last loaded layout + file metadata stamp, allowing warm openings to render at once.
#[derive(Clone)]
pub(crate) struct CachedLayout {
    pub(crate) board: Board,
    pub(crate) stamp: Option<FileStamp>,
    /// Monotonic UI save revision that produced `board` (0 for layouts loaded from disk).
    pub(crate) rev: u64,
    pub(crate) read_only: Option<ReadOnly>,
    pub(crate) copy_to_bad: bool,
    pub(crate) existed: bool,
}

/// Shared save queue across openings so writes serialize in order even across close/reopen.
#[derive(Default)]
pub(crate) struct SaveQueue {
    /// Held only on worker threads across disk I/O (never locked on the UI thread).
    pub(crate) writer: Mutex<Option<Store>>,
    /// Fresh `Store` from a disk load/warm open; consumed by the worker under `writer`.
    pub(crate) next_store: Mutex<Option<Store>>,
    /// Newest `(rev, board, session_id)` waiting to be written.
    pub(crate) pending: Mutex<Option<(u64, Board, u64)>>,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(crate) enum OpenOutcome {
    Focused(Instant),
    NoFocus,
}

#[cfg(test)]
type OpenObserver = Rc<dyn Fn(u64, OpenOutcome)>;

/// An in-progress closing fade on the warm window; cancelled immediately on re-open or off.
struct ActiveFade {
    timer: Timer,
    warm: Rc<WarmWindow>,
}

thread_local! {
    /// Where the jobs posted by workers arrive: they cannot carry an `Rc`.
    static LIVE: RefCell<Weak<Inner>> = const { RefCell::new(Weak::new()) };
}

/// A job for the UI thread that needs the popup.
pub(crate) type Delivery = Box<dyn FnOnce(&Rc<Inner>) + Send>;

pub(crate) struct Inner {
    pub(crate) host: Rc<dyn Host>,
    pub(crate) desktop: Rc<dyn Desktop>,
    session: RefCell<Option<Rc<Session>>>,
    /// Reusable hidden popup window kept warm while Quick Access is enabled.
    warm: RefCell<Option<Rc<WarmWindow>>>,
    /// Last layout read from disk so openings can render immediately while verifying the file.
    pub(crate) cached: RefCell<Option<CachedLayout>>,
    /// Shared layout save queue across openings.
    pub(crate) save_queue: Arc<SaveQueue>,
    /// Monotonic UI revision incremented on every queued save.
    save_rev: Cell<u64>,
    /// Number of queued save worker jobs that have not yet delivered their result to the UI thread.
    saves_in_flight: Cell<usize>,
    /// Active closing fade (timer + warm window), cancelled at once if reopened or turned off.
    fade: RefCell<Option<ActiveFade>>,
    /// Idle one-shot timer that pre-creates the warm window shortly after startup.
    warm_timer: Timer,
    /// Stops any idle icon pre-warming worker when Quick Access is turned off or refreshed.
    prewarm_stopped: RefCell<Arc<AtomicBool>>,
    /// Whether Quick Access is currently enabled; false drops the warm window and caches.
    pub(crate) enabled: Cell<bool>,
    /// The first import from Start is running.
    pub(crate) importing: Cell<bool>,
    /// Shell icons by target and physical size, while the app runs.
    pub(crate) icons: RefCell<Cache>,
    /// The starts of apps that Recent remembers.
    pub(crate) history: Arc<History>,
    /// The `Recent` setting, as last known.
    pub(crate) recent_on: Cell<bool>,
    /// Numbers openings and launches, so that late results find their owner or none.
    serial: Cell<u64>,
    #[cfg(test)]
    open_observer: RefCell<Option<OpenObserver>>,
}

impl Inner {
    pub(crate) fn next_serial(&self) -> u64 {
        self.serial.set(self.serial.get() + 1);
        self.serial.get()
    }

    pub(crate) fn session(&self) -> Option<Rc<Session>> {
        self.session.borrow().clone()
    }

    /// The open popup, if it is still the opening `id`.
    pub(crate) fn session_of(&self, id: u64) -> Option<Rc<Session>> {
        self.session().filter(|session| session.id() == id)
    }

    pub(crate) fn forget(&self, id: u64) -> Option<Rc<Session>> {
        let mut slot = self.session.borrow_mut();
        if slot.as_ref().is_some_and(|session| session.id() == id) {
            slot.take()
        } else {
            None
        }
    }

    /// A function any thread may call to run a job here.
    pub(crate) fn relay(&self) -> impl Fn(Delivery) + Send + Sync + Clone + 'static {
        let post = self.desktop.poster();
        move |job: Delivery| {
            post(Box::new(move || {
                let inner = LIVE.with(|live| live.borrow().upgrade());
                if let Some(inner) = inner {
                    inner.contained(|| job(&inner));
                }
            }));
        }
    }

    /// A panic closes the popup, destroys the warm window, and leaves the app running.
    pub(crate) fn contained(&self, run: impl FnOnce()) {
        if catch_unwind(AssertUnwindSafe(run)).is_err() {
            tracing::error!("Quick Access failed");
            self.warm_timer.stop();
            if let Ok(mut fade) = self.fade.try_borrow_mut()
                && let Some(active) = fade.take()
            {
                active.timer.stop();
                let _ = catch_unwind(AssertUnwindSafe(|| {
                    self.desktop
                        .hide_window(&active.warm.ui, active.warm.handle.get());
                }));
            }
            if let Ok(mut warm) = self.warm.try_borrow_mut()
                && let Some(w) = warm.take()
            {
                let _ = catch_unwind(AssertUnwindSafe(|| {
                    self.desktop.hide_window(&w.ui, w.handle.get());
                }));
            }
            let session = self
                .session
                .try_borrow_mut()
                .ok()
                .and_then(|mut s| s.take());
            if let Some(session) = session {
                // whatever it was doing may be half done: only get the window off the screen
                let _ = catch_unwind(AssertUnwindSafe(|| session.abandon()));
            }
        }
    }

    /// Takes a warm window (cancelling any in-progress closing fade) if one is parked.
    pub(crate) fn take_warm(&self) -> Option<Rc<WarmWindow>> {
        self.warm_timer.stop();
        if let Some(active) = self.fade.borrow_mut().take() {
            active.timer.stop();
            return Some(active.warm);
        }
        self.warm.borrow_mut().take()
    }

    /// Parks a clean, hidden warm window for the next opening (only while enabled).
    pub(crate) fn park_warm(&self, warm: Rc<WarmWindow>) {
        if self.enabled.get() {
            *self.warm.borrow_mut() = Some(warm);
        }
    }

    /// Starts the short closing fade on `warm`, parking it when done unless cancelled first.
    pub(crate) fn start_fade(self: &Rc<Self>, warm: Rc<WarmWindow>, handle: isize) {
        self.cancel_fade_discard();
        let timer = Timer::default();
        *self.fade.borrow_mut() = Some(ActiveFade {
            timer,
            warm: warm.clone(),
        });
        self.step_fade(handle, 1);
    }

    fn step_fade(self: &Rc<Self>, handle: isize, step: u8) {
        if step >= FADE_STEPS {
            if let Some(active) = self.fade.borrow_mut().take() {
                active.timer.stop();
                Session::reset_warm_ui(&active.warm);
                self.desktop.hide_window(&active.warm.ui, handle);
                self.park_warm(active.warm);
            }
            return;
        }
        let left = u16::from(FADE_STEPS - step) * 255 / u16::from(FADE_STEPS);
        self.desktop
            .set_alpha(handle, u8::try_from(left).unwrap_or(u8::MAX));
        let weak = Rc::downgrade(self);
        if let Some(active) = self.fade.borrow().as_ref() {
            active
                .timer
                .start(slint::TimerMode::SingleShot, FADE_STEP, move || {
                    if let Some(inner) = weak.upgrade() {
                        inner.contained(|| inner.step_fade(handle, step + 1));
                    }
                });
        }
    }

    fn cancel_fade_discard(&self) {
        if let Some(active) = self.fade.borrow_mut().take() {
            active.timer.stop();
            self.desktop
                .hide_window(&active.warm.ui, active.warm.handle.get());
        }
    }

    pub(crate) fn save_rev(&self) -> u64 {
        self.save_rev.get()
    }

    pub(crate) fn has_save_in_flight(&self) -> bool {
        self.saves_in_flight.get() > 0
    }

    pub(crate) fn set_store(&self, store: Store) {
        if !self.has_save_in_flight() {
            *self
                .save_queue
                .next_store
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(store);
        }
    }

    pub(crate) fn update_cached(&self, loaded: &Loaded, store: &Store, stamp: Option<FileStamp>) {
        if loaded.first_run || !self.enabled.get() || self.has_save_in_flight() {
            return;
        }
        let Some(board) = loaded.board.clone() else {
            return;
        };
        *self.cached.borrow_mut() = Some(CachedLayout {
            board,
            stamp,
            rev: self.save_rev.get(),
            read_only: loaded.read_only,
            copy_to_bad: store.copy_to_bad(),
            existed: store.existed(),
        });
    }

    /// Updates the cache on the UI thread as soon as a save is queued, before the worker runs.
    pub(crate) fn begin_save(
        &self,
        owner_id: u64,
        board: Board,
        (read_only, copy_to_bad, existed): (bool, bool, bool),
    ) -> u64 {
        let rev = self.save_rev.get() + 1;
        self.save_rev.set(rev);
        self.saves_in_flight.set(self.saves_in_flight.get() + 1);
        if self.enabled.get() {
            let mut slot = self.cached.borrow_mut();
            match slot.as_mut() {
                Some(cached) => {
                    cached.board = board.clone();
                    cached.stamp = None;
                    cached.rev = rev;
                }
                None => {
                    *slot = Some(CachedLayout {
                        board: board.clone(),
                        stamp: None,
                        rev,
                        read_only: read_only.then_some(ReadOnly::Unreadable),
                        copy_to_bad,
                        existed,
                    });
                }
            }
        }
        *self
            .save_queue
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some((rev, board, owner_id));
        rev
    }

    pub(crate) fn finish_save_noop(&self) {
        self.saves_in_flight
            .set(self.saves_in_flight.get().saturating_sub(1));
    }

    /// Records the file stamp once a save succeeds, ignoring late completions of older saves.
    pub(crate) fn finish_save_ok(&self, rev: u64, stamp: Option<FileStamp>) {
        self.saves_in_flight
            .set(self.saves_in_flight.get().saturating_sub(1));
        if !self.enabled.get() {
            return;
        }
        let mut slot = self.cached.borrow_mut();
        if let Some(cached) = slot.as_mut()
            && cached.rev == rev
        {
            cached.stamp = stamp;
            cached.copy_to_bad = false;
            cached.existed = true;
        }
    }

    pub(crate) fn finish_save_removed(&self, owner_id: u64, rev: u64) {
        self.saves_in_flight
            .set(self.saves_in_flight.get().saturating_sub(1));
        let mut slot = self.cached.borrow_mut();
        if slot.as_ref().is_some_and(|cached| cached.rev == rev) {
            *slot = None;
        }
        drop(slot);
        if let Some(session) = self.session_of(owner_id) {
            session.close(Close::Keep);
        }
    }

    /// Drops the cached layout on a failed save (unless a newer edit superseded it) so the
    /// next opening reads the real file from disk.
    pub(crate) fn finish_save_err(&self, owner_id: u64, rev: u64, board: Board) {
        self.saves_in_flight
            .set(self.saves_in_flight.get().saturating_sub(1));
        let mut slot = self.cached.borrow_mut();
        if slot.as_ref().is_some_and(|cached| cached.rev == rev) {
            *slot = None;
        }
        drop(slot);
        if self.save_rev.get() == rev {
            match self.session_of(owner_id) {
                Some(session) => {
                    session.remember_failed_save(board);
                    session.show_error(text::SAVE_FAILED.to_owned());
                }
                None => self.host.notice(text::SAVE_FAILED.to_owned()),
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn set_open_observer(&self, observer: Option<OpenObserver>) {
        *self.open_observer.borrow_mut() = observer;
    }

    #[cfg(test)]
    pub(crate) fn notify_open_settled(&self, session_id: u64, outcome: OpenOutcome) {
        let observer = self.open_observer.borrow().clone();
        if let Some(observer) = observer {
            observer(session_id, outcome);
        }
    }

    /// Idle warm-up: realizes a hidden window shortly after startup (only while enabled).
    pub(crate) fn schedule_warm_window(self: &Rc<Self>) {
        if !self.enabled.get()
            || self.warm.borrow().is_some()
            || self.session.borrow().is_some()
            || self.fade.borrow().is_some()
        {
            return;
        }
        let weak = Rc::downgrade(self);
        self.warm_timer
            .start(slint::TimerMode::SingleShot, WARM_DELAY, move || {
                if let Some(inner) = weak.upgrade() {
                    inner.contained(|| inner.create_warm_window());
                }
            });
    }

    fn create_warm_window(self: &Rc<Self>) {
        if !self.enabled.get()
            || self.warm.borrow().is_some()
            || self.session.borrow().is_some()
            || self.fade.borrow().is_some()
        {
            return;
        }
        let Ok(ui) = create_tool_window(ToolWindow::Inactive, QuickWindow::new) else {
            return;
        };
        apply_theme!(&ui, &self.host.appearance());
        ui.global::<Qa>()
            .set_motion(self.desktop.animations_enabled());
        let view = View::new(&ui);
        let warm = Rc::new(WarmWindow {
            ui,
            view,
            handle: Cell::new(0),
        });
        *self.warm.borrow_mut() = Some(warm.clone());
        let weak_warm = Rc::downgrade(&warm);
        let weak_inner = Rc::downgrade(self);
        self.desktop.warm_window(
            &warm.ui,
            Box::new(move |handle| {
                if let (Some(w), Some(inner)) = (weak_warm.upgrade(), weak_inner.upgrade()) {
                    if let Some(h) = handle {
                        w.handle.set(h);
                    }
                    if !inner.enabled.get() {
                        inner.warm.borrow_mut().take();
                    }
                }
            }),
        );
    }

    /// Pre-loads pinned tile icons for every connected monitor's DPI scale while idle.
    pub(crate) fn prewarm_icons(self: &Rc<Self>) {
        if !self.enabled.get() {
            return;
        }
        let Some(cached) = self.cached.borrow().clone() else {
            return;
        };
        let scales = self.desktop.monitor_scales();
        if scales.is_empty() {
            return;
        }
        let shell = self.desktop.shell();
        let state = State::new(cached.board, Tools::new(), self.host.show_tools(), |name| {
            shell.known_folder(name)
        });
        let tile_logical = state.metrics().icon;
        let cache = self.icons.borrow();
        let mut wanted: Vec<(ShellTarget, u32, u32)> = Vec::new();
        for scale in scales {
            let tile_size = icon_px(tile_logical, scale);
            let mini_size = icon_px(MINI_ICON, scale);
            let row_size = icon_px(ROW_ICON, scale);
            let card_size = icon_px(PICKER_ICON, scale);
            for (g, group) in state.board().groups.iter().enumerate() {
                let loose = state.board().is_loose(g);
                for (i, item) in group.items.iter().enumerate() {
                    let Some(target) = state.shell_target(&item.target) else {
                        continue;
                    };
                    let small = (!loose && i < 4).then_some(mini_size);
                    for size in [tile_size].into_iter().chain(small).chain([row_size]) {
                        let key = (target.clone(), size);
                        if !cache.contains_key(&key)
                            && !wanted.iter().any(|(t, s, _)| t == &target && *s == size)
                        {
                            wanted.push((target.clone(), size, card_size));
                        }
                    }
                }
            }
        }
        drop(cache);
        if wanted.is_empty() {
            return;
        }
        let prev = self
            .prewarm_stopped
            .replace(Arc::new(AtomicBool::new(false)));
        prev.store(true, Ordering::Relaxed);
        let stopped = self.prewarm_stopped.borrow().clone();
        let relay = self.relay();
        self.desktop.spawn(Box::new(move || {
            let started = Instant::now();
            let mut loaded = 0usize;
            for (target, size, card_size) in wanted {
                if stopped.load(Ordering::Relaxed) {
                    return;
                }
                let Icon::Image(image) = shell.icon(&target, size) else {
                    continue;
                };
                let shadow =
                    tt_ui::pictures::contact_shadow(&image.rgba, image.width, image.height);
                let card = (card_size != size).then(|| {
                    tt_core::resample::resize_rgba(
                        &image.rgba,
                        (image.width, image.height),
                        (card_size, card_size),
                    )
                    .map(|rgba| tt_win::shell_items::IconImage {
                        width: card_size,
                        height: card_size,
                        rgba,
                    })
                });
                loaded += 1;
                let stop_check = stopped.clone();
                relay(Box::new(move |inner| {
                    if stop_check.load(Ordering::Relaxed) || !inner.enabled.get() {
                        return;
                    }
                    let picture = Picture {
                        image: slint_image(&image),
                        shadow: shadow.map_or_else(Default::default, |s| s.image()),
                    };
                    let mut cache = inner.icons.borrow_mut();
                    cache.insert((target.clone(), size), picture);
                    if let Some(Some(small)) = card {
                        cache.insert_if_absent((target, card_size), || Picture {
                            image: slint_image(&small),
                            shadow: Default::default(),
                        });
                    }
                    drop(cache);
                    if let Some(session) = inner.session() {
                        session.render();
                    }
                }));
            }
            tracing::debug!(
                icons = loaded,
                ms = started.elapsed().as_millis() as u64,
                "Quick Access icons prewarmed"
            );
        }));
    }

    /// A launch answered. The popup that asked may be gone by now.
    pub(crate) fn launched(
        self: &Rc<Self>,
        ticket: u64,
        name: &str,
        result: Result<(), LaunchFailure>,
    ) {
        if let Some(session) = self.session()
            && session.awaits(ticket)
        {
            return session.launched(result);
        }
        match result {
            Ok(()) | Err(LaunchFailure::Cancelled) => {}
            Err(LaunchFailure::NotFound) => self.host.notice(text::missing_title(name)),
            Err(LaunchFailure::Failed(error)) => {
                self.host.notice(text::launch_failed(name, error));
            }
        }
    }

    /// Remembers that an app was started, unless Recent is off.
    pub(crate) fn record(&self, target: &ShellTarget) {
        let ShellTarget::App(app_id) = target else {
            return;
        };
        if !self.recent_on.get() {
            return;
        }
        let (history, folder) = (self.history.clone(), self.host.data_dir());
        let (generation, app_id) = (history.generation(), app_id.clone());
        self.desktop.spawn(Box::new(move || {
            let written = history.update(&folder, generation, |launches| {
                Session::recorded(launches, &app_id);
            });
            if let Err(error) = written {
                tracing::warn!(kind = ?error.kind(), "the history was not saved");
            }
        }));
    }

    /// Makes the first layout on a worker; an open popup shows it when it is there. Also
    /// caches the layout and kicks off idle icon/window pre-warming once ready.
    pub(crate) fn start_import(&self) {
        if self.importing.replace(true) {
            return;
        }
        let folder = self.host.data_dir();
        let (shell, relay) = (self.desktop.shell(), self.relay());
        let rev = self.save_rev.get();
        self.desktop.spawn(Box::new(move || {
            let notice = import::first_run(&folder, shell.as_ref());
            let (store, loaded, stamp) = Store::open_with_stamp(&folder);
            relay(Box::new(move |inner| {
                inner.importing.set(false);
                if let Some(notice) = notice {
                    inner.host.notice(notice.to_owned());
                }
                if !inner.has_save_in_flight() && inner.save_rev.get() == rev {
                    inner.update_cached(&loaded, &store, stamp);
                }
                if let Some(session) = inner.session() {
                    session.reload();
                } else if inner.enabled.get() {
                    inner.prewarm_icons();
                    inner.schedule_warm_window();
                }
            }));
        }));
    }

    fn open(self: &Rc<Self>, pressed_at: Instant) {
        if self.session.borrow().is_some() {
            return;
        }
        self.enabled.set(true);
        match Session::open(self, pressed_at) {
            Ok(session) => {
                *self.session.borrow_mut() = Some(session.clone());
                session.load();
            }
            Err(error) => {
                tracing::warn!(%error, "Quick Access did not open");
                self.host.notice(text::OPEN_FAILED.to_owned());
                #[cfg(test)]
                self.notify_open_settled(0, OpenOutcome::NoFocus);
            }
        }
    }

    fn drop_all(&self) {
        self.warm_timer.stop();
        self.prewarm_stopped.borrow().store(true, Ordering::Relaxed);
        self.cancel_fade_discard();
        let session = self.session.borrow_mut().take();
        if let Some(session) = session {
            session.abandon();
        }
        if let Some(warm) = self.warm.borrow_mut().take() {
            self.desktop.hide_window(&warm.ui, warm.handle.get());
        }
        *self.cached.borrow_mut() = None;
        self.icons.borrow_mut().clear();
    }
}

/// The popup of the app. Dropping it closes the popup.
pub struct QuickAccess {
    inner: Rc<Inner>,
}

impl QuickAccess {
    pub fn new(host: Rc<dyn Host>) -> Self {
        Self::with_desktop(host, Rc::new(System))
    }

    pub(crate) fn with_desktop(host: Rc<dyn Host>, desktop: Rc<dyn Desktop>) -> Self {
        let inner = Rc::new(Inner {
            host,
            desktop,
            session: RefCell::default(),
            warm: RefCell::default(),
            cached: RefCell::default(),
            save_queue: Arc::default(),
            save_rev: Cell::new(0),
            saves_in_flight: Cell::new(0),
            fade: RefCell::default(),
            warm_timer: Timer::default(),
            prewarm_stopped: RefCell::default(),
            enabled: Cell::new(true),
            importing: Cell::new(false),
            icons: RefCell::default(),
            history: Arc::default(),
            recent_on: Cell::new(true),
            serial: Cell::new(0),
            #[cfg(test)]
            open_observer: RefCell::default(),
        });
        LIVE.with(|live| *live.borrow_mut() = Rc::downgrade(&inner));
        Self { inner }
    }

    #[cfg(test)]
    pub(crate) fn inner(&self) -> &Rc<Inner> {
        &self.inner
    }

    #[cfg(test)]
    pub(crate) fn has_warm_window(&self) -> bool {
        self.inner.warm.borrow().is_some()
    }

    #[cfg(test)]
    pub(crate) fn icon_cache_bytes(&self) -> usize {
        self.inner.icons.borrow().byte_size()
    }

    pub fn is_open(&self) -> bool {
        self.inner.session.borrow().is_some()
    }

    /// Call once when the app starts: with no layout yet, it is made from Start's pins, and
    /// when idle the layout, pinned icons and popup window are prepared for instant opening.
    pub fn prepare(&self) {
        self.inner.contained(|| {
            self.inner.enabled.set(true);
            self.inner.start_import();
        });
    }

    /// Turns Quick Access on or off. Switching it off drops the warm window, timers and caches.
    pub fn set_enabled(&self, enabled: bool) {
        self.inner.contained(|| {
            let was = self.inner.enabled.replace(enabled);
            if !enabled {
                self.inner.drop_all();
            } else if !was && self.inner.cached.borrow().is_none() {
                self.inner.start_import();
            }
        });
    }

    /// Monitors or DPI scales changed: pre-warms pinned icons for any new scale.
    pub fn display_changed(&self) {
        self.inner.contained(|| {
            if self.inner.enabled.get() {
                self.inner.prewarm_icons();
            }
        });
    }

    /// Does nothing while the popup is open. `pressed_at` is when the request arrived.
    pub fn open(&self, pressed_at: Instant) {
        self.inner.contained(|| self.inner.open(pressed_at));
    }

    /// Opens the popup and adds what Start has pinned and the layout lacks.
    pub fn open_and_import(&self, pressed_at: Instant) {
        self.open(pressed_at);
        self.inner.contained(|| {
            if let Some(session) = self.inner.session() {
                session.import_when_loaded();
            }
        });
    }

    /// The settings page changed `Recent`. Off deletes the saved history.
    pub fn recent_changed(&self, on: bool) {
        self.inner.contained(|| {
            self.inner.recent_on.set(on);
            if on {
                return;
            }
            if let Some(session) = self.inner.session() {
                session.close(Close::Keep);
            }
            let history = self.inner.history.clone();
            let folder = self.inner.host.data_dir();
            history.forget_pending();
            let relay = self.inner.relay();
            self.inner.desktop.spawn(Box::new(move || {
                if history.replace(&folder, &[]).is_err() {
                    relay(Box::new(|inner| {
                        inner.host.notice(text::RECENT_OFF_CLEAR_FAILED.to_owned());
                    }));
                }
            }));
        });
    }

    /// The hotkey.
    pub fn toggle(&self, pressed_at: Instant) {
        self.inner.contained(|| match self.inner.session() {
            Some(session) => session.close(Close::Restore),
            None => self.inner.open(pressed_at),
        });
    }

    /// Closes and gives the focus back to the window that was in front.
    pub fn close(&self) {
        self.inner.contained(|| {
            if let Some(session) = self.inner.session() {
                session.close(Close::Restore);
            }
        });
    }
}

impl Drop for QuickAccess {
    fn drop(&mut self) {
        self.inner.enabled.set(false);
        self.inner.drop_all();
    }
}
