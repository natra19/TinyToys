//! Everything outside the switcher: windows, focus, thumbnails, keys, time and the native
//! side of its own window. The real one is [`live`]; tests use a fake.

use std::fmt;
use std::path::PathBuf;
use std::time::Instant;

use tt_core::Modifiers;
use tt_core::switcher::{RectF, Snapshot, WindowTab, WindowTabs};
use tt_ui::pictures::Bitmap;
use tt_win::app_tabs::{CancelToken, StartRead};
use tt_win::process::Icon;
use tt_win::window_style::Rect;
use tt_win::windows_list::WindowState;

use crate::ui::SwitcherWindow;

mod live;

pub(crate) use live::Live;

/// A live DWM thumbnail handle. Dropping it unregisters the thumbnail.
pub(crate) trait PreviewHandle {
    /// Updates destination rect and opacity together via `DwmUpdateThumbnailProperties`,
    /// skipping the call when neither changed.
    fn update(&self, area: RectF, scale: f32, opacity: u8);
    /// Updates only the DWM thumbnail opacity (`0..=255`) without moving or resizing it.
    fn set_opacity(&self, opacity: u8);
    /// Hides the thumbnail (`fVisible = false`) without unregistering it.
    fn hide(&self);
}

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

/// Opaque token identifying a live tab for `System::select_tab`.
#[derive(Clone)]
pub(crate) enum TabToken {
    Live(tt_win::app_tabs::Tab),
    #[cfg(test)]
    Fake(usize),
}

/// One tab read from a window. `Debug` prints only lengths and flags, never `title`.
#[derive(Clone)]
pub(crate) struct ReadTab {
    pub(crate) title: String,
    pub(crate) active: bool,
    pub(crate) token: TabToken,
}

impl fmt::Debug for ReadTab {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReadTab")
            .field("title_len", &self.title.len())
            .field("active", &self.active)
            .finish()
    }
}

/// Tab strip returned by `System::read_tabs`. `Debug` prints only counts/flags, never titles.
#[derive(Clone, Default)]
pub(crate) struct ReadTabs {
    pub(crate) items: Vec<ReadTab>,
    pub(crate) truncated: bool,
}

impl ReadTabs {
    pub(crate) fn to_core(&self) -> WindowTabs {
        WindowTabs {
            items: self
                .items
                .iter()
                .map(|t| WindowTab {
                    title: t.title.clone(),
                    active: t.active,
                })
                .collect(),
            truncated: self.truncated,
        }
    }
}

impl fmt::Debug for ReadTabs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReadTabs")
            .field("count", &self.items.len())
            .field("truncated", &self.truncated)
            .finish()
    }
}

/// What the worker brings.
pub(crate) enum Loaded {
    /// The full reading, with proper names and elevation.
    Facts(Box<Snapshot>),
    Icon(Box<IconSet>),
    /// Tabs read in the background for one window under `generation`.
    Tabs {
        window: isize,
        generation: u64,
        tabs: ReadTabs,
    },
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
    /// A live preview of `source` fitted into `area` of the window `on`, shown at initial
    /// DWM `opacity` (`0..=255`). Dropping the result removes it; `None` when unavailable.
    fn preview(
        &self,
        on: isize,
        source: isize,
        area: RectF,
        scale: f32,
        opacity: u8,
    ) -> Option<Box<dyn PreviewHandle>>;
    /// Whether `app_tabs` supports reading tabs of windows with this process/class.
    fn supports_tabs(&self, process: &str, class: &str) -> bool;
    /// Starts an asynchronous background tab read for `window`, delivering results via `on_done`.
    /// Distinguishes `StartRead::Busy` (same process still busy; retry shortly) from
    /// `StartRead::NotPossible` (gone, inaccessible, unsupported, or cancelled).
    fn read_tabs(
        &self,
        window: isize,
        token: CancelToken,
        on_done: Box<dyn FnOnce(ReadTabs) + Send>,
    ) -> StartRead;
    /// Fire-and-forget background tab activation after `window` has been brought to the front.
    fn select_tab(&self, window: isize, token: TabToken);
}
