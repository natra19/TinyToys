//! The state machine of one opening of the switcher ("Hold mode" and "Search mode").
//! The app feeds events in and carries out the effects, in order. Time is passed in.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::hotkey::Modifiers;

use super::list::{View, WindowList, WindowTabs, matching_tabs};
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
    /// User clicked a tab row of a listed window.
    ClickedTab {
        window: isize,
        tab: usize,
    },
    /// Real pointer movement landed on this listed window while the popup is visible.
    Hovered(isize),
    /// Real pointer movement landed on this tab row of a listed window.
    HoveredTab {
        window: isize,
        tab: usize,
    },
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
    /// Activate this window while ours is still up, then select `tab` in the background
    /// without delaying the window switch.
    SwitchTab {
        window: isize,
        tab: usize,
    },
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

/// Remembers the origin of consecutive Left/Right column steps so returning at once
/// restores the exact row left behind, even across shorter or scrolled columns.
#[derive(Clone, Copy, Debug)]
struct ColumnReturn {
    from: (usize, usize),
    visual_row: usize,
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
    /// Column count when the active layout is a thumbnail grid; `None` for other layouts.
    grid_cols: Option<usize>,
    /// True in the `Columns` layout: Left/Right wrap and remember the row left behind,
    /// and Up/Down cross between upper and lower column bands when two rows are shown.
    wrap_columns: bool,
    /// First visible row index of the currently wide column (for nearest-height Left/Right).
    column_first_row: usize,
    /// `(first_column, top_count, bottom_count)` of the visible bands in `Columns`.
    column_bands: (usize, usize, usize),
    /// Saved return target for immediate Left/Right reversals in `Columns`.
    column_return: Option<ColumnReturn>,
    /// True in `List` and `Compact`: apps fold/unfold and digits 1..=9 select apps.
    fold_apps: bool,
    /// True when the user pressed `Left` on a multi-window app to fold back to its app line.
    on_app_line: bool,
    /// Whether tabs are shown in this layout and enabled by `[window_switcher] show_tabs`.
    tabs_enabled: bool,
    /// Already-loaded tabs per window (never persisted, dropped with the session).
    tabs: HashMap<isize, WindowTabs>,
    /// Selected tab index inside `tabs[selected]` when a tab row is highlighted.
    selected_tab: Option<usize>,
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
            grid_cols: None,
            wrap_columns: false,
            column_first_row: 0,
            column_bands: (0, 0, 0),
            column_return: None,
            fold_apps: false,
            on_app_line: false,
            tabs_enabled: false,
            tabs: HashMap::new(),
            selected_tab: None,
        };
        let mut effects = vec![Effect::TakeFocus];
        if open == Open::Pinned {
            session.mode = Mode::Search;
            session.paint(&mut effects);
            effects.push(Effect::FocusSearch);
        }
        (session, effects)
    }

    pub fn set_grid_columns(&mut self, cols: Option<usize>) {
        self.grid_cols = cols.filter(|&c| c > 0);
    }

    pub fn set_columns_mode(&mut self, enabled: bool) {
        self.wrap_columns = enabled;
        self.column_return = None;
    }

    pub fn set_column_first_row(&mut self, first_row: usize) {
        self.column_first_row = first_row;
    }

    pub fn set_column_bands(&mut self, first_column: usize, top_count: usize, bottom_count: usize) {
        self.column_bands = (first_column, top_count, bottom_count);
    }

    pub fn set_fold_apps(&mut self, enabled: bool) {
        self.fold_apps = enabled;
        self.on_app_line = false;
    }

    pub fn fold_apps(&self) -> bool {
        self.fold_apps
    }

    pub fn on_app_line(&self) -> bool {
        self.on_app_line
    }

    pub fn set_tabs_enabled(&mut self, enabled: bool) {
        self.tabs_enabled = enabled;
        if !enabled {
            self.selected_tab = None;
        }
    }

    pub fn tabs_enabled(&self) -> bool {
        self.tabs_enabled
    }

    /// Stores loaded tabs for `window` (only strips with 2+ tabs). Returns `true` when the
    /// stored tabs changed.
    pub fn set_window_tabs(&mut self, window: isize, tabs: WindowTabs) -> bool {
        if !self.tabs_enabled || self.list.window(window).is_none() {
            return false;
        }
        if tabs.items.len() < 2 {
            let removed = self.tabs.remove(&window).is_some();
            if removed && self.selected == Some(window) {
                self.selected_tab = None;
            }
            return removed;
        }
        if self.tabs.get(&window) == Some(&tabs) {
            return false;
        }
        if self.selected == Some(window) && self.selected_tab.is_some_and(|t| t >= tabs.items.len())
        {
            self.selected_tab = None;
        }
        self.tabs.insert(window, tabs);
        true
    }

    pub fn window_tabs(&self, window: isize) -> Option<&WindowTabs> {
        self.tabs_enabled
            .then(|| self.tabs.get(&window))
            .flatten()
            .filter(|t| t.items.len() >= 2)
    }

    pub fn selected_tab(&self) -> Option<usize> {
        self.selected_tab
    }

    /// Indices of tabs of `window` visible under the current query (all tabs when not
    /// searching, only matching tabs when searching).
    pub fn visible_tab_indices(&self, window: isize) -> Vec<usize> {
        let Some(tabs) = self.window_tabs(window) else {
            return Vec::new();
        };
        matching_tabs(tabs, &self.query)
    }

    /// Preferred entry tab index when stepping `Right` into `window`'s tabs: its active tab
    /// if visible, otherwise the first visible tab.
    pub(super) fn entry_tab(&self, window: isize) -> Option<usize> {
        let indices = self.visible_tab_indices(window);
        if indices.is_empty() {
            return None;
        }
        let tabs = self.window_tabs(window)?;
        indices
            .iter()
            .copied()
            .find(|&idx| tabs.items.get(idx).is_some_and(|t| t.active))
            .or_else(|| indices.first().copied())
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
        self.column_return = None;
        let shown = self.view().flat();
        if !self.selected.is_some_and(|id| shown.contains(&id)) {
            self.selected = shown.first().copied();
        }
        vec![Effect::Refresh]
    }

    pub fn view(&self) -> View {
        if self.tabs_enabled {
            self.list.view_with_tabs(&self.query, &self.tabs)
        } else {
            self.list.view(&self.query)
        }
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
                text::search_hint_for(count, self.fold_apps)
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
        if id.is_some() && (id != self.selected || self.selected_tab.is_some()) {
            self.selected = id;
            self.selected_tab = None;
            self.message = None;
            effects.push(Effect::Refresh);
        }
    }

    fn set_query(&mut self, query: String, effects: &mut Vec<Effect>) {
        if query != self.query {
            self.query = query;
            self.selected = self.view().flat().first().copied();
            self.selected_tab = None;
            self.column_return = None;
            self.on_app_line = false;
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

    fn switch_to_tab(&mut self, window: isize, tab: usize, effects: &mut Vec<Effect>) {
        self.mode = Mode::Switching(window);
        effects.push(Effect::SwitchTab { window, tab });
    }
}
