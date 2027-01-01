//! The window: what it holds and how it is opened. [`actions`] is what the user can do,
//! [`paint`] what is shown, [`replies`] what the worker found.

mod actions;
mod keys;
mod menu;
mod paint;
mod replies;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::window::Theme as TitleTheme;
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{
    CloseRequestResponse, ComponentHandle, LogicalSize, ModelRc, PhysicalPosition, VecModel,
};
use tt_core::Appearance;
use tt_core::capture::{Picture, Rect};
use tt_core::convert::LocalTime;
use tt_ui::{apply_theme, release_modifiers};
use tt_win::focus::Target;

use super::cache::Cache;
use super::disk::Disk;
use super::items::{Folders, Item, Tab};
use super::layout::Layout;
use super::selection::Selection;
use super::worker::{Job, Key, Purpose, Reply, Worker};
use crate::output::Workers;
use crate::shot::Place;
use crate::ui::{LibraryHeading, LibraryTile, LibraryWindow, Tokens};

/// The window's logical size.
const SIZE: (f32, f32) = (980.0, 680.0);
/// Thumbnails kept, far above what one screen shows.
pub(crate) const KEPT: usize = 160;

/// What the window asks of its owner. Never sent while the window's state is borrowed; the
/// owner must not drop the window from inside the call.
pub(crate) enum Request {
    /// A picture read for the edit window, a pin or the reading panel.
    Picture {
        purpose: Purpose,
        path: PathBuf,
        picture: Picture,
        taken: LocalTime,
    },
    Trim {
        path: PathBuf,
        bytes: u64,
        length: Duration,
    },
    /// These files are not where they were: renamed or deleted.
    Gone(Vec<PathBuf>),
    CaptureNow,
    Settings,
    Closed,
}

pub(crate) struct Setup {
    pub folders: Folders,
    pub disk: Arc<dyn Disk>,
    /// Off in tests, which run the work themselves.
    pub threaded: bool,
}

/// A question that is open.
pub(crate) enum Confirm {
    Recycle(Vec<PathBuf>),
    ForGood(Vec<PathBuf>),
}

/// What Windows gave for a file.
pub(crate) struct Shown {
    pub side: u32,
    pub image: Option<slint::Image>,
    pub length: Option<Duration>,
}

pub(crate) struct State {
    pub folders: Folders,
    /// Tells the answer of the last read from those before.
    pub generation: u64,
    pub loaded: bool,
    pub items: Vec<Item>,
    pub unreadable: usize,
    pub folder_count: usize,
    pub today: LocalTime,
    pub tab: Tab,
    pub query: String,
    /// The items on the tab that match the search.
    pub shown: Vec<usize>,
    pub layout: Layout,
    /// The headings of the layout.
    pub headings: Vec<String>,
    pub selection: Selection,
    pub cursor: Option<PathBuf>,
    pub cache: Cache<Key, Shown>,
    /// What the open menu acts on.
    pub menu: Vec<PathBuf>,
    pub renaming: Option<PathBuf>,
    pub confirm: Option<Confirm>,
    pub toasts: i32,
}

impl State {
    /// The shown item at a position of the grid.
    pub(crate) fn at(&self, index: usize) -> Option<&Item> {
        self.shown.get(index).map(|&at| &self.items[at])
    }

    pub(crate) fn index_of(&self, path: &std::path::Path) -> Option<usize> {
        self.shown
            .iter()
            .position(|&at| self.items[at].path == path)
    }

    /// The paths shown, in their order.
    pub(crate) fn order(&self) -> Vec<&std::path::Path> {
        self.shown
            .iter()
            .map(|&at| self.items[at].path.as_path())
            .collect()
    }

    /// The selection in the order shown; else the item with the cursor.
    pub(crate) fn targets(&self) -> Vec<PathBuf> {
        if self.selection.is_empty() {
            let cursor = self.cursor.as_deref().and_then(|c| self.index_of(c));
            return cursor
                .and_then(|i| self.at(i))
                .map(|item| vec![item.path.clone()])
                .unwrap_or_default();
        }
        self.order()
            .into_iter()
            .filter(|path| self.selection.contains(path))
            .map(std::path::Path::to_path_buf)
            .collect()
    }
}

pub(crate) struct Inner {
    pub(super) ui: LibraryWindow,
    pub(super) disk: Arc<dyn Disk>,
    pub(super) worker: RefCell<Option<Worker>>,
    /// Brings the worker's replies back to this thread, until dropped.
    replies: RefCell<Workers>,
    events: Rc<dyn Fn(Request)>,
    pub(super) state: RefCell<State>,
    pub(super) tiles: Rc<VecModel<LibraryTile>>,
    pub(super) headings: Rc<VecModel<LibraryHeading>>,
}

pub(crate) struct Library(pub(super) Rc<Inner>);

impl Library {
    pub(crate) fn new(
        setup: Setup,
        appearance: &Appearance,
        events: impl Fn(Request) + 'static,
    ) -> Result<Self, slint::PlatformError> {
        let Setup {
            folders,
            disk,
            threaded,
        } = setup;
        let ui = LibraryWindow::new()?;
        apply_theme!(&ui, appearance);
        let tiles = Rc::new(VecModel::default());
        let headings = Rc::new(VecModel::default());
        ui.set_tiles(ModelRc::from(Rc::clone(&tiles)));
        ui.set_headings(ModelRc::from(Rc::clone(&headings)));
        let today = disk.today();
        let inner = Rc::new(Inner {
            ui,
            disk,
            worker: RefCell::default(),
            replies: RefCell::new(Workers::named("tt-library")),
            events: Rc::new(events),
            state: RefCell::new(State {
                folders,
                generation: 0,
                loaded: false,
                items: Vec::new(),
                unreadable: 0,
                folder_count: 0,
                today,
                tab: Tab::All,
                query: String::new(),
                shown: Vec::new(),
                layout: Layout::default(),
                headings: Vec::new(),
                selection: Selection::default(),
                cursor: None,
                cache: Cache::new(KEPT),
                menu: Vec::new(),
                renaming: None,
                confirm: None,
                toasts: 0,
            }),
            tiles,
            headings,
        });
        let weak = Rc::downgrade(&inner);
        let send = Mutex::new(inner.replies.borrow_mut().stream(move |reply: Reply| {
            if let Some(inner) = weak.upgrade() {
                inner.reply(reply);
            }
        }));
        let post = Arc::new(move |reply: Reply| {
            (send.lock().unwrap_or_else(PoisonError::into_inner))(reply);
        });
        *inner.worker.borrow_mut() = Some(Worker::new(Arc::clone(&inner.disk), post, threaded));
        inner.wire();
        Ok(Self(inner))
    }

    /// Shows the window in the middle of the work area with the keyboard, and reads the folders.
    pub(crate) fn show(
        &self,
        appearance: &Appearance,
        place: Place,
    ) -> Result<(), slint::PlatformError> {
        let ui = &self.0.ui;
        if !place.work.is_empty() {
            place_window(ui, place.work, place.dpi);
        }
        ui.show()?;
        ui.invoke_focus_grid();
        self.0.rescan();
        let dark = appearance.dark;
        crate::native::when_made(ui, move |ui, handle| {
            tt_win::dpi_drag::keep_steady_when_dragged(handle);
            title_theme(ui, dark);
            activate(handle);
        });
        Ok(())
    }

    /// A second request for the window.
    pub(crate) fn bring_forward(&self) {
        let window = self.0.ui.window();
        window.set_minimized(false);
        if let Some(handle) = crate::native::handle(window) {
            activate(handle);
        }
        self.0.ui.invoke_focus_grid();
        self.0.rescan();
    }

    pub(crate) fn minimize(&self) {
        self.0.ui.window().set_minimized(true);
    }

    pub(crate) fn set_theme(&self, appearance: &Appearance) {
        apply_theme!(&self.0.ui, appearance);
        title_theme(&self.0.ui, appearance.dark);
    }

    pub(crate) fn settings_changed(&self, folders: Folders) {
        let moved = {
            let mut state = self.0.state.borrow_mut();
            let moved = state.folders != folders;
            state.folders = folders;
            moved
        };
        if moved {
            self.0.rescan();
        }
        self.0.paint();
    }

    /// TinyToys made or changed a file.
    pub(crate) fn files_changed(&self) {
        self.0.rescan();
    }

    pub(crate) fn toast(&self, text: &str) {
        self.0.toast(text);
    }

    /// Closes the window. The thread of its worker, which finishes what was asked for.
    pub(crate) fn close(self) -> Option<JoinHandle<()>> {
        let worker = self.0.worker.borrow_mut().take();
        worker.and_then(Worker::stop)
    }

    #[cfg(test)]
    pub(crate) fn inner(&self) -> &Rc<Inner> {
        &self.0
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        release_modifiers(self.ui.window());
        if let Err(error) = self.ui.hide() {
            tracing::warn!(%error, "the captures window was not hidden");
        }
    }
}

impl Inner {
    pub(super) fn send(&self, request: Request) {
        (self.events)(request);
    }

    /// Reads the folders again. Scroll position, selection and thumbnails stay.
    pub(super) fn rescan(&self) {
        let job = {
            let mut state = self.state.borrow_mut();
            state.generation += 1;
            Job::Scan {
                generation: state.generation,
                folders: state.folders.list(),
            }
        };
        self.job(job);
    }

    pub(super) fn job(&self, job: Job) {
        if let Some(worker) = self.worker.borrow().as_ref() {
            worker.push(job);
        }
    }

    pub(super) fn toast(&self, text: &str) {
        let serial = {
            let mut state = self.state.borrow_mut();
            state.toasts = state.toasts.wrapping_add(1);
            state.toasts
        };
        self.ui.set_toast(text.into());
        self.ui.set_toast_serial(serial);
    }

    fn wire(self: &Rc<Self>) {
        let ui = &self.ui;
        macro_rules! on {
            ($callback:ident, |$inner:ident $(, $arg:ident)*| $body:expr) => {{
                let weak = Rc::downgrade(self);
                ui.$callback(move |$($arg),*| {
                    if let Some($inner) = weak.upgrade() {
                        $body;
                    }
                });
            }};
        }
        on!(on_tab_requested, |inner, at| inner.set_tab(at));
        on!(on_searched, |inner, text| inner.search(&text));
        on!(on_resized, |inner| inner.relayout());
        on!(on_scrolled, |inner| inner.paint());
        on!(on_open, |inner, index, control, shift| inner
            .clicked(index, control, shift));
        on!(on_check, |inner, index, shift| inner.check(index, shift));
        on!(on_menu, |inner, index, x, y| inner.open_menu(index, (x, y)));
        on!(on_drag, |inner, index| inner.drag(index));
        on!(on_picked, |inner, id| inner.picked(&id));
        on!(on_menu_closed, |inner| inner.close_menu());
        on!(on_open_folder, |inner| inner.open_folder());
        on!(on_open_settings, |inner| inner.send(Request::Settings));
        on!(on_capture_now, |inner| inner.send(Request::CaptureNow));
        on!(on_copy_files, |inner| inner.copy_files());
        on!(on_delete_selected, |inner| inner.delete());
        on!(on_clear_selection, |inner| inner.clear_selection());
        on!(on_rename_accepted, |inner, text| inner.rename(&text));
        on!(on_rename_cancelled, |inner| inner.end_rename());
        on!(on_confirmed, |inner| inner.confirmed());
        on!(on_cancelled, |inner| inner.cancelled());
        on!(on_toast_expired, |inner| inner.ui.set_toast("".into()));
        let weak = Rc::downgrade(self);
        ui.on_key(move |text, control, shift| {
            weak.upgrade()
                .is_some_and(|inner| inner.key(&text, control, shift))
        });
        let weak = Rc::downgrade(self);
        ui.window().on_close_requested(move || {
            if let Some(inner) = weak.upgrade() {
                inner.send(Request::Closed);
            }
            // hidden when it is dropped
            CloseRequestResponse::KeepWindowShown
        });
        let weak = Rc::downgrade(self);
        ui.window().on_winit_window_event(move |_, event| {
            if matches!(event, WindowEvent::Focused(true))
                && let Some(inner) = weak.upgrade()
            {
                inner.rescan();
            }
            EventResult::Propagate
        });
    }
}

fn place_window(ui: &LibraryWindow, work: Rect, dpi: u32) {
    let scale = dpi as f32 / 96.0;
    // the title bar is part of the window
    let fits = |logical: f32, work: u32, frame: f32| logical.min(work as f32 / scale - frame);
    let size = LogicalSize::new(
        fits(SIZE.0, work.width, 16.0),
        fits(SIZE.1, work.height, 48.0),
    );
    ui.window().set_size(size);
    let middle = |start: i64, length: u32, logical: f32| {
        (start + (i64::from(length) - (logical * scale).round() as i64).max(0) / 2) as i32
    };
    ui.window().set_position(PhysicalPosition::new(
        middle(work.left(), work.width, size.width),
        middle(work.top(), work.height, size.height + 32.0),
    ));
}

fn title_theme(ui: &LibraryWindow, dark: bool) {
    let title = if dark {
        TitleTheme::Dark
    } else {
        TitleTheme::Light
    };
    ui.window()
        .with_winit_window(|native| native.set_theme(Some(title)));
}

fn activate(handle: isize) {
    // not winit's `focus_window`: it injects an Alt press that can stay down
    if !Target::from_window(handle).is_some_and(|target| target.activate()) {
        tracing::debug!("the captures window did not get the keyboard");
    }
}
