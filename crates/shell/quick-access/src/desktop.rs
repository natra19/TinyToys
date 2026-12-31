//! The desktop behind the popup, so that tests can stand in for Windows.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use tt_core::quick_access::{Item, OpenWindow, Point};
use tt_win::shell_items::{App, Icon, LaunchFailure, Presence, ShellTarget};

mod system;

pub(crate) use system::System;
#[cfg(test)]
pub(crate) use system::{PresentStats, present_stats, reset_present_stats};

/// Where the popup is about to open. Physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Screen {
    pub cursor: Point,
    /// `(left, top, right, bottom)`.
    pub work: (i32, i32, i32, i32),
    pub bounds: (i32, i32, i32, i32),
    pub scale: f32,
}

/// One open window of the switcher's list. Holds a title and paths: never log it.
#[derive(Clone, Default)]
pub(crate) struct RunningWindow {
    pub id: isize,
    pub pid: u32,
    pub title: String,
    pub minimized: bool,
    pub facts: OpenWindow,
}

/// The window that was in front before the popup.
pub(crate) trait FocusTarget {
    fn activate(&self);
}

/// What happens to the popup's native window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Signal {
    /// The popup has the keyboard. Its handle, 0 where there is none.
    Focused(isize),
    FocusLost,
    /// The popup could not take the keyboard.
    NoFocus,
}

pub(crate) type Job = Box<dyn FnOnce() + Send>;
/// Runs a job on the UI thread; callable from any thread.
pub(crate) type Poster = Arc<dyn Fn(Job) + Send + Sync>;
pub(crate) type LaunchDone = Box<dyn FnOnce(Result<(), LaunchFailure>) + Send>;
pub(crate) type DialogDone = Box<dyn FnOnce(Option<PathBuf>) + Send>;

/// Called on the UI thread; none of these blocks for long.
pub(crate) trait Desktop {
    fn screen(&self) -> Option<Screen>;
    /// Distinct scale factors of all connected monitors, for idle icon pre-warming.
    fn monitor_scales(&self) -> Vec<f32> {
        self.screen().map(|s| vec![s.scale]).unwrap_or_default()
    }
    fn animations_enabled(&self) -> bool;
    fn foreground(&self) -> Option<Rc<dyn FocusTarget>>;
    /// Realizes a warm popup off-screen and hidden (without taking focus), then reports its
    /// native handle.
    fn warm_window(&self, ui: &crate::ui::QuickWindow, ready: Box<dyn FnOnce(Option<isize>)>);
    /// Shows the window at `place` (`x, y, width, height`), paints a finished frame before
    /// revealing, takes the keyboard and reports. `handle` is 0 when not realized yet.
    fn present(
        &self,
        ui: &crate::ui::QuickWindow,
        place: (i32, i32, i32, i32),
        handle: isize,
        signal: Rc<dyn Fn(Signal)>,
    ) -> Result<(), slint::PlatformError>;
    /// Hides the warm popup so it takes no repaints, focus, or window-list visibility.
    fn hide_window(&self, ui: &crate::ui::QuickWindow, handle: isize);
    /// Moves and sizes the popup.
    fn resize(&self, window: isize, place: (i32, i32, i32, i32));
    /// Opacity of the whole popup, for the closing fade.
    fn set_alpha(&self, window: isize, alpha: u8);
    /// Brings another program's window forward; `false` when it cannot.
    fn switch_to(&self, window: isize, pid: u32) -> bool;
    /// The Windows file or folder dialog, owned by `owner`. Returns how to close it, `None`
    /// when it did not open.
    fn pick_path(&self, owner: isize, folder: bool, done: DialogDone) -> Option<Box<dyn Fn()>>;
    fn launch(&self, target: ShellTarget, done: LaunchDone);
    /// Runs a job on a worker thread.
    fn spawn(&self, job: Job);
    fn poster(&self) -> Poster;
    fn shell(&self) -> Arc<dyn Shell>;
}

/// The queries that block; call them on a worker.
pub(crate) trait Shell: Send + Sync {
    fn icon(&self, target: &ShellTarget, size: u32) -> Icon;
    fn exists(&self, target: &ShellTarget) -> Presence;
    fn pinned_exe(&self, target: &ShellTarget) -> Option<PathBuf>;
    /// The installed apps; `None` when they cannot be read.
    fn apps(&self) -> Option<Vec<App>>;
    /// The apps pinned in Start; `None` when they cannot be read.
    fn start_pins(&self) -> Option<Vec<Item>>;
    /// The open windows without `own`.
    fn windows(&self, own: isize) -> Vec<RunningWindow>;
    /// Reads no disk, so it may be called anywhere.
    fn known_folder(&self, name: &str) -> Option<String>;
}
