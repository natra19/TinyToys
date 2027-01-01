//! What goes into the flow and what comes out of a step.

use tt_core::capture::document::{Colour, Width};
use tt_core::capture::{Point, Rect};

use super::{Failure, Key};
use crate::annotate::Tool;
use crate::output::Finish;
use crate::pick::ScreenPick;
use tt_core::settings::RecordFormat;

use crate::record::Choices;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    #[default]
    Region,
    Window,
    Screen,
    Scrolling,
    /// The picked area is recorded, not captured.
    Record,
}

/// A command of the mode strip, a toolbar, a menu or the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Region,
    Window,
    /// Enters Screen mode (or selects the only monitor at once).
    Screen,
    /// Chooses a specific monitor from the Screen picker map (sorted index), or toggles it
    /// when one or more screens are already ticked.
    PickScreen(usize),
    /// Toggles a monitor's tick in the Screen picker without taking immediately.
    ToggleScreen(usize),
    /// Toggles all monitors' ticks (used when pressing Space on `All screens`).
    ToggleAllScreens,
    /// Takes the currently ticked set of monitors (their bounding box with unticked monitors masked).
    TakeTickedScreens,
    /// Chooses all monitors joined in Windows' arrangement.
    PickAllScreens,
    /// Pointer hovered/left a screen entry in the Screen picker panel.
    HoverScreen(Option<ScreenPick>),
    /// Chooses a window by its handle from the Window picker panel.
    PickWindow(isize),
    /// Pointer or keyboard highlighted a window entry in the Window picker panel.
    HoverWindow(Option<isize>),
    DelayMenu,
    /// Seconds.
    Delay(u32),
    LastRegion,
    /// The mode in the strip, the button in the toolbar.
    Scrolling,
    /// As `Scrolling`, for recording.
    Record,
    /// The setup bar.
    Format(RecordFormat),
    OtherFormat,
    SystemSound,
    Microphone,
    Clicks,
    Countdown,
    RecordStart,
    OpenSettings,
    /// The captures window.
    Library,
    Close,
    Copy,
    Save,
    Edit,
    /// Pin the selection to the screen.
    Pin,
    /// Read text or a QR code in it.
    Read,
    Annotate,
    Tool(Tool),
    Pick(crate::annotate::Pick),
    Colour(Colour),
    Width(Width),
    Pixelate(bool),
    /// One step of the pixelate cell size.
    Cell(bool),
    Undo,
    Redo,
    /// Leaves annotating; the drawings stay.
    Done,
    /// Closes the capture, asking first when there are drawings.
    Cancel,
    /// Answers of the discard question.
    Keep,
    Discard,
    /// Ends the text being typed.
    TextDone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Input {
    Moved {
        at: Point,
    },
    /// The left button.
    Pressed {
        at: Point,
        clicks: u8,
        control: bool,
    },
    Released {
        at: Point,
        control: bool,
    },
    DragLost,
    Key {
        key: Key,
        shift: bool,
        control: bool,
    },
    Do(Action),
    /// The content of the text box.
    Text(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Stay,
    /// The capture ends without a picture.
    Close,
    /// Close the capture and open the Screen Capture settings page.
    OpenSettings,
    /// Close the capture and open the captures window.
    OpenLibrary,
    /// Hand [`super::Flow::shot`] to the output.
    Finish(Finish),
    /// Close, wait so many seconds, freeze again.
    Delay(u32),
    /// Close, then capture this area while it scrolls.
    Scroll(Rect),
    /// Close, count down, record this area.
    Record(Rect, Choices),
    /// The setup bar's choices changed.
    Remember(Choices),
    Fail(Failure),
    /// Give the keyboard to the chrome.
    FocusChrome,
}
