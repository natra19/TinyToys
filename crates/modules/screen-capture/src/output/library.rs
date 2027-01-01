//! The captures window belongs to the output: what it opens (the edit window, the trim window,
//! a pin, the reading panel) is the output's already.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use slint::Timer;
use tt_core::capture::names::Stamp;
use tt_core::capture::{Picture, Rect};
use tt_core::convert::LocalTime;
use tt_core::paths::Environment;
use tt_win::known_folders::{CaptureFolder, capture_folder};

use super::{After, Held, Inner, Options, extras};
use crate::library::disk::Disk;
use crate::library::items::Folders;
use crate::library::window::{Library, Request, Setup};
use crate::library::worker::Purpose;
use crate::record::card::Clip;
use crate::record::session::Saved;
use crate::shot::{Place, Shot};

/// The window, while it is open, and what outlives it.
pub(super) struct Captures {
    pub(super) window: RefCell<Option<Library>>,
    /// Threads of closed windows, which may still be finishing what was asked for.
    threads: RefCell<Vec<JoinHandle<()>>>,
    pub(super) disk: RefCell<Arc<dyn Disk>>,
    capture_now: RefCell<Rc<dyn Fn()>>,
}

impl Default for Captures {
    fn default() -> Self {
        #[cfg(not(test))]
        let disk: Arc<dyn Disk> = Arc::new(crate::library::disk::LiveDisk);
        // a test must never reach the real clipboard or folders
        #[cfg(test)]
        let disk: Arc<dyn Disk> = Arc::new(crate::library::tests::FakeDisk::default());
        Self {
            window: RefCell::default(),
            threads: RefCell::default(),
            disk: RefCell::new(disk),
            capture_now: RefCell::new(Rc::new(|| {})),
        }
    }
}

impl Captures {
    /// Module off and quit: the window goes and its thread is waited for.
    pub(super) fn end(&self) {
        let thread = self.window.take().and_then(Library::close);
        let mut threads = self.threads.take();
        threads.extend(thread);
        for thread in threads {
            if thread.join().is_err() {
                tracing::error!("the captures thread panicked");
            }
        }
    }

    fn close(&self) {
        let thread = self.window.take().and_then(Library::close);
        let mut threads = self.threads.borrow_mut();
        threads.retain(|thread| !thread.is_finished());
        threads.extend(thread);
    }
}

/// The effective folders of the settings.
fn folders(options: &Options) -> Folders {
    let environment = Environment::from_process();
    let folder = |kind, setting: &str| {
        capture_folder(kind, setting, &environment)
            .map_err(|error| tracing::warn!(%error, "no folder for captures"))
            .ok()
    };
    Folders {
        screenshots: folder(CaptureFolder::Screenshots, &options.screenshots_folder),
        recordings: folder(CaptureFolder::Recordings, &options.recordings_folder),
    }
}

/// The monitor under the pointer: where the window and what it opens appear.
fn place() -> Place {
    let screen = extras::here();
    Place {
        work: screen.work,
        dpi: screen.dpi,
    }
}

fn stamp(time: LocalTime) -> Stamp {
    Stamp {
        year: time.year,
        month: time.month,
        day: time.day,
        hour: time.hour,
        minute: time.minute,
        second: time.second,
    }
}

impl Inner {
    /// Opens the window, or brings the open one forward.
    pub(super) fn open_library(self: &Rc<Self>) {
        if let Some(library) = self.captures.window.borrow().as_ref() {
            library.bring_forward();
            return;
        }
        let setup = {
            let options = self.options.borrow();
            Setup {
                folders: folders(&options),
                disk: Arc::clone(&self.captures.disk.borrow()),
                threaded: !cfg!(test),
            }
        };
        let appearance = *self.appearance.borrow();
        let weak = Rc::downgrade(self);
        let made = Library::new(setup, &appearance, move |request| {
            if let Some(inner) = weak.upgrade() {
                inner.library_request(request);
            }
        })
        .and_then(|library| {
            library.show(&appearance, place())?;
            Ok(library)
        });
        match made {
            Ok(library) => *self.captures.window.borrow_mut() = Some(library),
            Err(error) => tracing::error!(%error, "the captures window could not be shown"),
        }
    }

    pub(super) fn library_settings(&self) {
        if let Some(library) = self.captures.window.borrow().as_ref() {
            let options = self.options.borrow();
            library.settings_changed(folders(&options));
        }
    }

    /// A file was made or changed: the open window reads its folders again.
    pub(super) fn files_changed(&self) {
        if let Ok(window) = self.captures.window.try_borrow()
            && let Some(library) = window.as_ref()
        {
            library.files_changed();
        }
    }

    pub(super) fn library_toast(&self, text: &str) {
        if let Ok(window) = self.captures.window.try_borrow()
            && let Some(library) = window.as_ref()
        {
            library.toast(text);
        }
    }

    pub(super) fn library_request(self: &Rc<Self>, request: Request) {
        match request {
            Request::Picture {
                purpose,
                path,
                picture,
                taken,
            } => self.from_library(purpose, path, picture, taken),
            Request::Trim {
                path,
                bytes,
                length,
            } => {
                let clip = Clip {
                    saved: Saved {
                        path,
                        bytes,
                        duration: length,
                        warnings: Vec::new(),
                    },
                    place: place(),
                    picture: None,
                };
                self.open_trim(&clip);
            }
            Request::Gone(paths) => self.forget(&paths),
            Request::CaptureNow => {
                if let Some(library) = self.captures.window.borrow().as_ref() {
                    library.minimize();
                }
                let capture = Rc::clone(&self.captures.capture_now.borrow());
                capture();
            }
            Request::Settings => {
                let open = Rc::clone(&self.open_settings.borrow());
                open();
            }
            Request::Closed => {
                let weak = Rc::downgrade(self);
                // not from inside a callback of the window
                Timer::single_shot(Duration::ZERO, move || {
                    if let Some(inner) = weak.upgrade() {
                        inner.captures.close();
                    }
                });
            }
        }
    }

    fn from_library(
        self: &Rc<Self>,
        purpose: Purpose,
        path: PathBuf,
        picture: Picture,
        taken: LocalTime,
    ) {
        if purpose == Purpose::Edit
            && let Some((preview, shown)) = self.preview.borrow().as_ref()
            && shown.borrow().original.as_ref() == Some(&path)
        {
            preview.focus();
            return;
        }
        let Some(mut shot) = Shot::new(picture, stamp(taken), place()) else {
            return;
        };
        shot.at = None::<Rect>;
        let mut held = Held::new(shot);
        held.original = Some(path);
        let held = Rc::new(RefCell::new(held));
        match purpose {
            Purpose::Edit => self.open_preview(&held),
            Purpose::Pin => {
                if let Err(refused) = self.pin(&held, extras::Asked::Overlay) {
                    self.library_toast(refused.text());
                }
            }
            Purpose::Read => self.read_held(&held, None),
        }
    }

    /// These files were renamed or deleted: a later save must not go to where they were.
    fn forget(&self, gone: &[PathBuf]) {
        let was = |saved: &Option<PathBuf>| {
            saved
                .as_deref()
                .is_some_and(|saved| gone.iter().any(|path| same_file(path, saved)))
        };
        let preview = self.preview.borrow();
        let shown = preview.as_ref().map(|(_, held)| held);
        let last = self.last.borrow();
        for held in [shown, last.as_ref()].into_iter().flatten() {
            let mut held = held.borrow_mut();
            if was(&held.shot.saved) {
                held.shot.saved = None;
                held.outcome.saved = false;
            }
        }
    }
}

/// The same path, whatever the case of its letters: a saved path and a listed one may differ
/// in how the folder was spelled.
fn same_file(a: &Path, b: &Path) -> bool {
    let plain = |path: &Path| path.to_string_lossy().replace('/', "\\").to_lowercase();
    plain(a) == plain(b)
}

impl After {
    /// The `Captures` window.
    pub(crate) fn open_library(&self) {
        self.0.open_library();
    }

    /// What `Capture now` in the captures window does.
    pub(crate) fn on_capture_now(&self, capture: impl Fn() + 'static) {
        *self.0.captures.capture_now.borrow_mut() = Rc::new(capture);
    }
}
