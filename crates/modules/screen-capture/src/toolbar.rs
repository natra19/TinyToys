//! What the chrome around the frozen screen shows (the mode strip, the toolbars, the panels,
//! the text box) and where each goes. Pure: the windows are in `module/chrome.rs`.

mod place;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use tt_core::capture::{Picture, Point, Rect};

pub(crate) use place::{beside, over, strip as place_strip};

use crate::annotate::{Controls, TextBox};
use crate::flow::{Mode, Monitor};
use crate::pick::{ScreenMap, ScreenPick, WindowEntry};
use crate::record::Choices;

/// A selection, and the monitor the chrome beside it goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Anchor {
    pub rect: Rect,
    pub monitor: Monitor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Strip {
    pub mode: Mode,
    /// The monitor under the pointer.
    pub monitor: Monitor,
    /// A pointer moved by the keys, to stay clear of. The mouse must be able to reach the
    /// strip, so it does not count.
    pub avoid: Option<Point>,
    pub has_last: bool,
    pub show_settings: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bar {
    /// With whether `Record` is enabled (disabled when unticked monitors are masked inside `rect`).
    Selected(Anchor, bool),
    /// The setup bar of a recording.
    /// With whether Windows can record an MP4.
    Record(Anchor, Choices, bool),
    Annotate(Anchor, Controls),
}

/// A short message over the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Panel {
    pub title: &'static str,
    pub body: &'static str,
    /// What it lies over the middle of.
    pub over: Anchor,
}

impl Panel {
    pub(crate) fn protected(over: Anchor) -> Self {
        Self {
            title: "This window blocks capture.",
            body: "It appears black in screenshots and recordings.",
            over,
        }
    }

    pub(crate) fn message(title: &'static str, monitor: Monitor) -> Self {
        Self {
            title,
            body: "",
            over: Anchor {
                rect: monitor.bounds,
                monitor,
            },
        }
    }
}

/// Prepared small thumbnails of each monitor and of the joined virtual desktop.
pub(crate) struct ScreenThumbs {
    pub per_monitor: Vec<Option<Picture>>,
    pub all: Option<Picture>,
}

/// State of the Screen picker panel.
#[derive(Clone)]
pub(crate) struct ScreenPicker {
    pub monitor: Monitor,
    pub map: ScreenMap,
    pub active: ScreenPick,
    /// Sorted indices into `map.tiles` that are ticked for multi-screen capture.
    pub ticked: Vec<usize>,
    pub thumbs: Arc<ScreenThumbs>,
}

impl PartialEq for ScreenPicker {
    fn eq(&self, other: &Self) -> bool {
        self.monitor == other.monitor
            && self.map == other.map
            && self.active == other.active
            && self.ticked == other.ticked
            && Arc::ptr_eq(&self.thumbs, &other.thumbs)
    }
}

/// State of the Window picker panel. No `Debug` so window titles cannot reach logs.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct WindowPicker {
    pub monitor: Monitor,
    pub windows: Vec<WindowEntry>,
    pub active: Option<isize>,
}

/// Everything beside the overlay itself.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Chrome {
    pub strip: Option<Strip>,
    pub delay_menu: Option<Monitor>,
    pub bar: Option<Bar>,
    pub panel: Option<Panel>,
    pub text: Option<TextBox>,
    /// The question about drawings that would be lost.
    pub dialog: Option<Anchor>,
    pub screen_picker: Option<ScreenPicker>,
    pub window_picker: Option<WindowPicker>,
}
