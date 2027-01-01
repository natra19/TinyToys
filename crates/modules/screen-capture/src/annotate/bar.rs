//! What the annotate bar and its keys mean, shared by the overlay and the preview: the control
//! ids, the properties the bar shows and the key of each command.

use tt_core::capture::document::{Colour, Width};
use tt_core::settings::RecordFormat;

use super::{Controls, Pick, Tool};
use crate::flow::{Action, Key};

const TOOLS: [(&str, Tool); 11] = [
    ("select", Tool::Select),
    ("arrow", Tool::Arrow),
    ("box", Tool::Box),
    ("ellipse", Tool::Ellipse),
    ("line", Tool::Line),
    ("pen", Tool::Pen),
    ("text", Tool::Text),
    ("highlight", Tool::Highlight),
    ("number", Tool::Number),
    ("hide", Tool::Hide),
    ("crop", Tool::Crop),
];
/// The palette in the order of the swatches and of keys 1 to 9 and 0.
const COLOURS: [Colour; 11] = [
    Colour::Red,
    Colour::Orange,
    Colour::Yellow,
    Colour::Green,
    Colour::Blue,
    Colour::Black,
    Colour::Lime,
    Colour::Cyan,
    Colour::Violet,
    Colour::Pink,
    Colour::White,
];
const WIDTHS: [Width; 3] = [Width::Thin, Width::Medium, Width::Thick];

/// The command behind a control's id.
pub(crate) fn action(id: &str) -> Option<Action> {
    let indexed = |prefix: &str| id.strip_prefix(prefix)?.parse::<usize>().ok();
    let pick = |pick| Some(Action::Pick(pick));
    if let Some(i) = indexed("style-") {
        return pick(Pick::Choose(i));
    }
    if let Some(i) = indexed("recent-") {
        return pick(Pick::Recent(i));
    }
    if let Some((channel, value)) = id.strip_prefix("channel-").and_then(|c| c.split_once('-')) {
        return pick(Pick::Channel(channel.parse().ok()?, value.parse().ok()?));
    }
    if let Some(tool) = id.strip_prefix("tool-") {
        return TOOLS
            .iter()
            .find(|(name, _)| *name == tool)
            .map(|&(_, t)| Action::Tool(t));
    }
    if let Some(index) = indexed("colour-") {
        return COLOURS.get(index).copied().map(Action::Colour);
    }
    if let Some(index) = indexed("width-") {
        return WIDTHS.get(index).copied().map(Action::Width);
    }
    Some(match id {
        "styles" => Action::Pick(Pick::Styles),
        "edge" => Action::Pick(Pick::Edge),
        "custom" => Action::Pick(Pick::Custom),
        "apply-colour" => Action::Pick(Pick::Apply),
        "sample" => Action::Pick(Pick::Sample),
        "close-panel" => Action::Pick(Pick::Close),
        "hide-blur" => Action::Pick(Pick::Choose(2)),
        "region" => Action::Region,
        "window" => Action::Window,
        "screen" => Action::Screen,
        "delay" => Action::DelayMenu,
        "delay-3" => Action::Delay(3),
        "delay-5" => Action::Delay(5),
        "delay-10" => Action::Delay(10),
        "last-region" => Action::LastRegion,
        "app-settings" => Action::OpenSettings,
        "library" => Action::Library,
        "close" => Action::Close,
        "copy" => Action::Copy,
        "save" => Action::Save,
        "edit" => Action::Edit,
        "pin" => Action::Pin,
        "read" => Action::Read,
        "annotate" => Action::Annotate,
        "scrolling" if crate::SCROLLING_CAPTURE => Action::Scrolling,
        "record" => Action::Record,
        "rec-format-mp4" => Action::Format(RecordFormat::Mp4),
        "rec-format-gif" => Action::Format(RecordFormat::Gif),
        "rec-system" => Action::SystemSound,
        "rec-mic" => Action::Microphone,
        "rec-clicks" => Action::Clicks,
        "rec-countdown" => Action::Countdown,
        "rec-start" => Action::RecordStart,
        "undo" => Action::Undo,
        "redo" => Action::Redo,
        "hide-solid" => Action::Pixelate(false),
        "hide-pixelate" => Action::Pixelate(true),
        "cell-smaller" => Action::Cell(false),
        "cell-larger" => Action::Cell(true),
        "done" => Action::Done,
        "cancel" => Action::Cancel,
        "keep" => Action::Keep,
        "discard" => Action::Discard,
        "text-done" => Action::TextDone,
        _ => return None,
    })
}

/// The bar's properties.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BarValues {
    pub tool: &'static str,
    /// Index of the chosen colour and width, -1 for none.
    pub colour: i32,
    pub stroke: i32,
    pub pixelate: bool,
    pub blur: bool,
    /// The pixelate cell or the blur strength.
    pub cell: i32,
    pub can_undo: bool,
    pub can_redo: bool,
}

impl BarValues {
    pub(crate) fn of(controls: &Controls) -> Self {
        let prefs = controls.prefs;
        let index = |found: Option<usize>| found.map_or(-1, |i| i as i32);
        Self {
            tool: TOOLS
                .iter()
                .find(|(_, t)| *t == prefs.tool)
                .map_or("", |(name, _)| name),
            colour: index(COLOURS.iter().position(|c| *c == prefs.style.colour)),
            stroke: index(WIDTHS.iter().position(|w| *w == prefs.style.width)),
            pixelate: prefs.pixelate,
            blur: prefs.blur,
            cell: if prefs.blur { prefs.sigma } else { prefs.cell } as i32,
            can_undo: controls.can_undo,
            can_redo: controls.can_redo,
        }
    }
}

/// What a key does while annotating; `Esc` and the arrows are each surface's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keyed {
    Do(Action),
    Delete,
    /// `[` and `]`.
    Size {
        up: bool,
    },
}

pub(crate) fn keyed(key: Key, control: bool) -> Option<Keyed> {
    let action = match (key, control) {
        (Key::Enter, _) => Action::Copy,
        (Key::Char('S'), true) => Action::Save,
        (Key::Char('Z'), true) => Action::Undo,
        (Key::Char('Y'), true) => Action::Redo,
        (Key::Delete, _) => return Some(Keyed::Delete),
        (Key::Char(c), false) => match c {
            'V' => Action::Tool(Tool::Select),
            'A' => Action::Tool(Tool::Arrow),
            'R' => Action::Tool(Tool::Box),
            'E' => Action::Tool(Tool::Ellipse),
            'F' => Action::Pick(Pick::Styles),
            'L' => Action::Tool(Tool::Line),
            'P' => Action::Tool(Tool::Pen),
            'T' => Action::Tool(Tool::Text),
            'H' => Action::Tool(Tool::Highlight),
            'N' => Action::Tool(Tool::Number),
            'B' => Action::Tool(Tool::Hide),
            'C' => Action::Tool(Tool::Crop),
            '1'..='9' => Action::Colour(COLOURS[usize::from(c as u8 - b'1')]),
            '0' => Action::Colour(COLOURS[9]),
            '[' | ']' => return Some(Keyed::Size { up: c == ']' }),
            _ => return None,
        },
        _ => return None,
    };
    Some(Keyed::Do(action))
}
