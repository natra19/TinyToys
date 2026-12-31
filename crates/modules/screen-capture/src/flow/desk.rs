//! The frozen screen as the flow sees it.

use tt_core::capture::document::TextRaster;
use tt_core::capture::{Picture, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Monitor {
    pub bounds: Rect,
    pub work: Rect,
    pub dpi: u32,
}

impl Monitor {
    /// The scale in percent.
    pub(crate) fn percent(&self) -> u32 {
        (self.dpi * 100 + 48) / 96
    }
}

/// A window listed when the screen was frozen, front first. No `Debug`: the title must not
/// reach a log.
#[derive(Clone)]
pub(crate) struct WindowInfo {
    pub id: isize,
    pub pid: u32,
    pub bounds: Rect,
    pub title: String,
    /// A taskbar, a flyout, a tool window or one without a title: a click on the screen takes
    /// it, the window picker leaves it out.
    pub unlisted: bool,
    /// It appears black in screenshots.
    pub blocked: bool,
    /// Minimised to the taskbar: listed last and disabled in the window picker.
    pub minimized: bool,
}

/// Why a capture cannot go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The screen could not be read: locked, or a system prompt is open.
    Screen,
    /// The overlay could not be shown.
    Overlay,
    /// The monitors changed.
    Display,
    Memory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowError {
    Closed,
    /// Its own pixels cannot be had: the frozen screen is used.
    Unavailable,
}

/// The remembered last capture region. When taken from a ticked subset of monitors, `screens`
/// holds the included monitor bounds so unticked monitors inside `rect` stay masked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LastRegion {
    pub rect: Rect,
    pub screens: Option<Vec<Rect>>,
}

impl LastRegion {
    pub(crate) fn plain(rect: Rect) -> Self {
        Self {
            rect,
            screens: None,
        }
    }
}

pub(crate) trait Desk {
    fn monitors(&self) -> &[Monitor];
    fn windows(&self) -> &[WindowInfo];
    /// The frozen pixels of `area`; what is on no monitor is transparent.
    fn picture(&self, area: Rect) -> Result<Picture, Failure>;
    /// The frozen pixels of `area`, copying only from monitors whose bounds are in `allowed`.
    /// Excluded monitors stay transparent, identical to gaps between monitors.
    fn picture_from(&self, area: Rect, allowed: &[Rect]) -> Result<Picture, Failure>;
    fn window_picture(&self, window: isize) -> Result<Picture, WindowError>;
    fn raster(&self) -> Box<dyn TextRaster>;
}
