//! Everything outside the switcher: windows, focus, thumbnails, keys, time and the native
//! side of its own window. The real one is [`live`]; tests use a fake.

use std::any::Any;
use std::path::PathBuf;
use std::time::Instant;

use tt_core::Modifiers;
use tt_core::switcher::{RectF, Snapshot};
use tt_ui::pictures::Bitmap;
use tt_win::process::Icon;
use tt_win::window_style::Rect;
use tt_win::windows_list::WindowState;

use crate::ui::SwitcherWindow;

mod live;

pub(crate) use live::Live;

/// The monitor the switcher opens on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Screen {
    /// The work area in physical px.
    pub(crate) work: Rect,
    pub(crate) scale: f32,
}

/// Where the icon of one app is read from.
#[derive(Clone)]
pub(crate) struct IconJob {
    pub(crate) identity: String,
    pub(crate) window: isize,
    pub(crate) app_id: Option<String>,
    pub(crate) exe: Option<PathBuf>,
}

/// Physical pixel icon sides needed for one opening of Quick Switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IconSizes {
    pub(crate) row: u32,
    pub(crate) caption: u32,
    pub(crate) preview: u32,
}

/// One resampled icon and its contact shadow, both made off the UI thread.
pub(crate) struct SizedIcon {
    pub(crate) icon: Icon,
    pub(crate) shadow: Option<Bitmap>,
}

/// All three sized icons for one app, boxed in [`Loaded`] to keep enum variants compact.
pub(crate) struct IconSet {
    pub(crate) identity: String,
    pub(crate) row: SizedIcon,
    pub(crate) caption: SizedIcon,
    pub(crate) preview: SizedIcon,
}

/// What the worker brings.
pub(crate) enum Loaded {
    /// The full reading, with proper names and elevation.
    Facts(Box<Snapshot>),
    Icon(Box<IconSet>),
}

pub(crate) type Deliver = Box<dyn Fn(Loaded) + Send>;
/// Called once the native window exists, or cannot.
pub(crate) type Ready = Box<dyn FnOnce(Option<isize>)>;

pub(crate) trait System {
    /// The fast reading of the windows; `None` when they cannot be listed.
    fn read(&self) -> Option<Snapshot>;
    /// Reads the slow facts and the icons on a worker.
    fn load(&self, icons: Vec<IconJob>, sizes: IconSizes, deliver: Deliver);
    fn screen(&self) -> Option<Screen>;
    /// Shows `ui` unpainted at `at`; `ready` gets its handle once it exists, or `None`.
    fn show(&self, ui: &SwitcherWindow, at: Rect, ready: Ready)
    -> Result<(), slint::PlatformError>;
    /// Paints the unpainted window.
    fn reveal(&self, window: isize, at: Rect);
    /// Opacity of the whole window, for the closing fade.
    fn set_alpha(&self, window: isize, alpha: u8);
    /// Brings a window to the front; true when it got there.
    fn activate(&self, window: isize) -> bool;
    fn state(&self, window: isize, pid: u32) -> WindowState;
    fn is_elevated(&self, window: isize) -> bool;
    fn is_foreground(&self, window: isize) -> bool;
    fn held(&self) -> Modifiers;
    fn right_alt_down(&self) -> bool;
    fn now(&self) -> Instant;
    fn animations(&self) -> bool;
    /// A live preview of `source` fitted into `area` of the window `on`. Dropping the
    /// result removes it; `None` when there is nothing to show.
    fn preview(&self, on: isize, source: isize, area: RectF, scale: f32) -> Option<Box<dyn Any>>;
}
