//! The state machine of one opening of the switcher ("Hold mode" and "Search mode").
//! The app feeds events in and carries out the effects, in order. Time is passed in.

use std::time::{Duration, Instant};

use crate::hotkey::Modifiers;

use super::list::{View, WindowList};
use super::listing::Snapshot;
use super::text;

mod events;
#[cfg(test)]
mod tests;

/// From the key press to the first paint in hold mode.
const PAINT_DELAY: Duration = Duration::from_millis(250);
/// From the key press until taking the focus is given up.
const FOCUS_BOUND: Duration = Duration::from_millis(600);
const FOCUS_RETRY: Duration = Duration::from_millis(30);

/// Which of the three hotkeys was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    Forward,
    /// The chord plus Shift.
    Backward,
    /// The chord plus Ctrl: opens for searching.
    Pinned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrow {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchFailure {
    /// The window no longer exists.
    Closed,
    NotResponding,
    /// Activation failed and the window is elevated.
    Elevated,
    Other,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Event {
    /// A hotkey, or its repeat, while open.
    Hotkey(Open),
    /// Our window is in the foreground; `held` is read with `GetAsyncKeyState` right now.
    FocusGained {
        held: Modifiers,
        now: Instant,
    },
    /// Taking the focus was tried and our window is not in the foreground.
    FocusMissing {
        now: Instant,
    },
    PaintDelayElapsed,
    /// A modifier went up. `synthetic` releases (winit makes them on focus loss) count for
    /// nothing.
    ModifierReleased {
        still_held: Modifiers,
        synthetic: bool,
    },
    FocusLost,
    /// `altgr`: it is the made-up left Ctrl of an AltGr press (right Alt is down).
    LeftCtrlPressed {
        altgr: bool,
    },
    SearchClicked,
    /// Text typed while the search field does not take it (Alt is down).
    Letter(String),
    /// Backspace while the search field does not take it.
    Backspace,
    /// The search field's text changed.
    QueryChanged(String),
    Digit {
        digit: u8,
        alt: bool,
    },
    Arrow(Arrow),
    Tab {
        back: bool,
    },
    Enter {
        composing: bool,
    },
    /// Esc, or anything else that cancels (the Quick Access hotkey).
    Escape,
    Clicked(isize),
    Switched,
    SwitchFailed(SwitchFailure),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Activate our window, then send `FocusGained` or `FocusMissing`.
    TakeFocus,
    /// The same, after this long.
    RetryFocus(Duration),
    /// Send `PaintDelayElapsed` after this long.
    StartPaintTimer(Duration),
    /// Show the window (it was created unpainted).
    Paint,
    FocusSearch,
    /// Selection, query, list or message changed: read them again.
    Refresh,
    /// Activate this window while ours is still up, then send `Switched` or `SwitchFailed`.
    Switch(isize),
    /// Activate the window that was in front when the switcher opened.
    RestoreOriginal,
    /// Destroy the window. No effect follows.
    Close,
    /// Show the notice `text::COULD_NOT_OPEN`.
    CouldNotOpen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Waiting for the focus.
    Pending,
    Held,
    Search,
    /// Waiting for `Switched` or `SwitchFailed`.
    Switching(isize),
    Closed,
}

pub struct Session {
    list: WindowList,
    /// The modifiers of the registered hotkey.
    required: Modifiers,
    mode: Mode,
    pressed_at: Instant,
    focused: bool,
    /// A switch failed and the focus is being taken back.
    reclaiming: bool,
    painted: bool,
    query: String,
    selected: Option<isize>,
    message: Option<String>,
}

impl Session {
    /// The hotkey was pressed while closed. `required` are the modifiers of the registered
    /// hotkey, `pressed_at` the time of the press.
    pub fn open(
        list: WindowList,
        open: Open,
        required: Modifiers,
        pressed_at: Instant,
    ) -> (Self, Vec<Effect>) {
        let selected = match open {
            Open::Backward => list.view("").flat().last().copied(),
            Open::Forward | Open::Pinned => list.previous(),
        };
        let mut session = Self {
            list,
            required,
            mode: Mode::Pending,
            pressed_at,
            focused: false,
            reclaiming: false,
            painted: false,
            query: String::new(),
            selected,
            message: None,
        };
        let mut effects = vec![Effect::TakeFocus];
        if open == Open::Pinned {
            session.mode = Mode::Search;
            session.paint(&mut effects);
            effects.push(Effect::FocusSearch);
        }
        (session, effects)
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn painted(&self) -> bool {
        self.painted
    }

    pub fn list(&self) -> &WindowList {
        &self.list
    }

    /// See [`WindowList::enrich`]. The names it brings can change what a query finds.
    pub fn enrich(&mut self, snapshot: &Snapshot) -> Vec<Effect> {
        self.list.enrich(snapshot);
        let shown = self.view().flat();
        if !self.selected.is_some_and(|id| shown.contains(&id)) {
            self.selected = shown.first().copied();
        }
        vec![Effect::Refresh]
    }

    pub fn view(&self) -> View {
        self.list.view(&self.query)
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn selected(&self) -> Option<isize> {
        self.selected
    }

    /// The failure shown in the header (role alert).
    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    pub fn hint(&self) -> String {
        match self.mode {
            Mode::Pending | Mode::Held => text::hold_hint(self.required),
            _ => {
                let count =
                    (!self.query.is_empty()).then(|| (self.view().flat().len(), self.list.len()));
                text::search_hint(count)
            }
        }
    }

    /// Title and second line of the block shown instead of columns.
    pub fn empty_block(&self) -> Option<(String, &'static str)> {
        if self.list.is_empty() {
            Some((text::NO_WINDOWS.to_owned(), text::NO_WINDOWS_HELP))
        } else if self.view().columns.is_empty() {
            Some((text::no_match(&self.query), text::NO_MATCH_HELP))
        } else {
            None
        }
    }

    fn paint(&mut self, effects: &mut Vec<Effect>) {
        if !self.painted {
            self.painted = true;
            effects.push(Effect::Paint);
        }
    }

    fn select(&mut self, id: Option<isize>, effects: &mut Vec<Effect>) {
        if id.is_some() && id != self.selected {
            self.selected = id;
            self.message = None;
            effects.push(Effect::Refresh);
        }
    }

    fn set_query(&mut self, query: String, effects: &mut Vec<Effect>) {
        if query != self.query {
            self.query = query;
            self.selected = self.view().flat().first().copied();
            self.message = None;
            effects.push(Effect::Refresh);
        }
    }

    fn pin(&mut self, effects: &mut Vec<Effect>) {
        self.paint(effects);
        self.mode = Mode::Search;
        effects.push(Effect::FocusSearch);
        effects.push(Effect::Refresh);
    }

    fn close(&mut self, effects: &mut Vec<Effect>) {
        self.mode = Mode::Closed;
        effects.push(Effect::Close);
    }

    fn cancel(&mut self, effects: &mut Vec<Effect>) {
        effects.push(Effect::RestoreOriginal);
        self.close(effects);
    }

    fn switch_to(&mut self, id: isize, effects: &mut Vec<Effect>) {
        self.mode = Mode::Switching(id);
        effects.push(Effect::Switch(id));
    }
}
