//! The History view: the entry of the device list, what the view asks of the module's history
//! and what it shows. Records are held only while the view is visible; nothing here samples
//! or runs a timer.

#[cfg(test)]
pub(crate) mod fake;
mod moment;
mod render;
pub(crate) mod source;
pub(crate) mod state;
mod text;
mod wiring;

use std::rc::Rc;

use slint::ComponentHandle;
use tt_core::settings::PerformanceTab;

use self::moment::Moment;
use self::render::Drawn;
use self::source::{Archive, HistoryEvent};
use self::state::{State, Taken};
use super::Inner;
use crate::ui::{HistData, HistKey, PerfData, RailKey};

const CLEARED: &str = "History cleared";
const NOT_CLEARED: &str = "Couldn't delete some history files.";
const NO_EARLIER: &str = "No earlier high was found.";
const NO_LATER: &str = "No later high was found.";
/// The factor of `+` and `-`.
const KEY_ZOOM: f64 = 0.5;

/// Lives as long as the window.
#[derive(Default)]
pub(super) struct View {
    archive: Option<Rc<dyn Archive>>,
    /// The History entry is the selected one, whether its tab is shown or not.
    shown: bool,
    /// From the first time the view is shown.
    state: Option<State>,
    confirming: bool,
    /// The direction of the search under way.
    searching: i32,
    drawn: Drawn,
    moment: Moment,
}

impl View {
    fn now_ms(&self) -> i64 {
        self.archive.as_ref().map_or(0, |a| a.now_ms())
    }
}

impl Inner {
    /// Where the records come from. Without it the view says that history is off.
    pub(crate) fn set_archive(&self, archive: Rc<dyn Archive>) {
        self.state.borrow_mut().history.archive = Some(archive);
        self.history_sync();
    }

    /// The entry, or `Ctrl+H` on any tab.
    pub(super) fn open_history(&self) {
        let (was, tab) = {
            let mut state = self.state.borrow_mut();
            let was = std::mem::replace(&mut state.history.shown, true);
            (was, state.view.tab)
        };
        if !was {
            // what had the keyboard may be gone with the pane
            self.ui.invoke_hold_keyboard();
            let data = self.ui.global::<PerfData<'_>>();
            data.set_focus_serial(data.get_focus_serial() + 1);
        }
        if tab == PerformanceTab::Performance {
            self.history_sync();
        } else {
            self.set_tab(PerformanceTab::Performance);
        }
    }

    /// A device was chosen instead.
    pub(super) fn close_history(&self) {
        let was = std::mem::replace(&mut self.state.borrow_mut().history.shown, false);
        if was {
            self.history_sync();
        }
    }

    /// The keys of the device list that concern the entry below it.
    pub(super) fn history_rail_key(&self, key: RailKey) -> bool {
        let (shown, last, selected) = {
            let state = self.state.borrow();
            let (selected, count) = state.perf.position();
            (state.history.shown, count.checked_sub(1), selected)
        };
        match key {
            RailKey::Down if !shown && selected == last => self.open_history(),
            RailKey::End if !shown => self.open_history(),
            RailKey::Down | RailKey::End if shown => {}
            RailKey::Up if shown => {
                // the last device, which the entry is below
                self.state.borrow_mut().perf.key(RailKey::End);
                self.close_history();
                self.device_moved();
            }
            RailKey::Home if shown => {
                self.state.borrow_mut().perf.key(RailKey::Home);
                self.close_history();
                self.device_moved();
            }
            _ => return false,
        }
        true
    }

    pub(super) fn history_shown(&self) -> bool {
        let state = self.state.borrow();
        state.history.shown && state.view.tab == PerformanceTab::Performance
    }

    pub(super) fn history_confirming(&self) -> bool {
        self.state.borrow().history.confirming
    }

    /// Starts or ends holding records, after the tab or the selection changed.
    pub(super) fn history_sync(&self) {
        let visible = self.history_shown();
        let data = self.ui.global::<HistData<'_>>();
        data.set_shown(self.state.borrow().history.shown);
        let archive = self.state.borrow().history.archive.clone();
        if let Some(archive) = &archive {
            archive.watch(visible);
        }
        {
            let history = &mut self.state.borrow_mut().history;
            let now = history.now_ms();
            if visible {
                let width = history.drawn.width();
                let state = history.state.get_or_insert_with(|| State::new(now));
                state.width = width;
                if state.data.is_none() {
                    state.files_changed(now);
                }
            } else {
                if let Some(state) = history.state.as_mut() {
                    state.drop_data();
                }
                history.confirming = false;
                history.drawn.clear();
                history.moment.clear();
            }
        }
        if visible {
            self.history_refresh();
        } else {
            data.set_confirming(false);
        }
    }

    /// Loads what the view needs and shows what it has.
    pub(super) fn history_refresh(&self) {
        if !self.history_shown() {
            return;
        }
        let wanted = {
            let history = &mut self.state.borrow_mut().history;
            let now = history.now_ms();
            let archive = history.archive.clone();
            archive.zip(history.state.as_mut().and_then(|s| s.wanted(now)))
        };
        if let Some((archive, (span, request))) = wanted {
            archive.load(span.from_ms, span.to_ms, request);
        }
        self.render_history();
    }

    /// Changes the state by what the user did, then loads and shows.
    pub(super) fn history_act(&self, change: impl FnOnce(&mut State, i64)) {
        {
            let history = &mut self.state.borrow_mut().history;
            let now = history.now_ms();
            if let Some(state) = history.state.as_mut() {
                change(state, now);
            }
        }
        self.history_refresh();
    }

    /// As [`Inner::history_act`] for what only moves the cursor.
    pub(super) fn history_point(&self, change: impl FnOnce(&mut State)) {
        self.history_act(|state, _| change(state));
    }

    pub(super) fn history_key(&self, key: HistKey) {
        match key {
            HistKey::Left | HistKey::Right => {
                let direction = if key == HistKey::Left { -1 } else { 1 };
                {
                    let history = &mut self.state.borrow_mut().history;
                    if let Some(state) = history.state.as_mut() {
                        state.step(direction, history.drawn.columns());
                    }
                }
                self.history_refresh();
            }
            HistKey::PageUp => self.history_act(|state, now| state.page(-1, now)),
            HistKey::PageDown => self.history_act(|state, now| state.page(1, now)),
            HistKey::Home => self.history_home(),
            HistKey::End => self.history_act(State::latest),
            HistKey::Enter => self.history_point(State::pin),
            HistKey::ZoomIn => self.history_act(|state, now| {
                state.zoom(KEY_ZOOM, state.anchor(), now);
            }),
            HistKey::ZoomOut => self.history_act(|state, now| {
                state.zoom(1.0 / KEY_ZOOM, state.anchor(), now);
            }),
        }
    }

    pub(super) fn history_jump(&self, direction: i32) {
        self.history_search(direction, |state, now| state.jump(direction.into(), now));
    }

    pub(super) fn history_home(&self) {
        self.history_search(0, State::home);
    }

    /// A move that may have to load days the view does not hold.
    fn history_search(
        &self,
        direction: i32,
        search: impl FnOnce(&mut State, i64) -> Option<(state::Span, u64)>,
    ) {
        let (load, none) = {
            let history = &mut self.state.borrow_mut().history;
            let now = history.now_ms();
            history.searching = direction;
            let archive = history.archive.clone();
            let Some(state) = history.state.as_mut() else {
                return;
            };
            // a load under way is left to finish
            if state.searching() {
                return;
            }
            let before = (state.range, state.cursor);
            let load = search(state, now);
            let none = load.is_none() && before == (state.range, state.cursor);
            (archive.zip(load), none)
        };
        if let Some((archive, (span, request))) = load {
            archive.load(span.from_ms, span.to_ms, request);
        } else if none {
            self.history_none(direction);
        }
        self.history_refresh();
    }

    fn history_none(&self, direction: i32) {
        match direction {
            -1 => self.toast(NO_EARLIER),
            1 => self.toast(NO_LATER),
            _ => {}
        }
    }

    /// `Esc` unpins.
    pub(super) fn history_escape(&self) -> bool {
        if !self.history_shown() {
            return false;
        }
        let unpinned = {
            let mut state = self.state.borrow_mut();
            state.history.state.as_mut().is_some_and(State::unpin)
        };
        if unpinned {
            self.render_history();
        }
        unpinned
    }

    pub(super) fn history_confirm(&self, open: bool) {
        self.state.borrow_mut().history.confirming = open;
        self.ui.global::<HistData<'_>>().set_confirming(open);
    }

    pub(super) fn history_event(&self, event: HistoryEvent) {
        match event {
            HistoryEvent::Moment(request, processes) => {
                let taken = self
                    .state
                    .borrow_mut()
                    .history
                    .moment
                    .take(request, processes);
                if taken {
                    self.render_history();
                }
            }
            HistoryEvent::Loaded(request, loaded) => {
                let (next, not_found, direction) = {
                    let history = &mut self.state.borrow_mut().history;
                    let now = history.now_ms();
                    let archive = history.archive.clone();
                    let Some(state) = history.state.as_mut() else {
                        return;
                    };
                    let taken = state.take(request, loaded, now);
                    let not_found = taken == Taken::NotFound;
                    let next = match taken {
                        Taken::Stale => return,
                        Taken::Again(span, request) => archive.map(|a| (a, span, request)),
                        Taken::Shown | Taken::NotFound => None,
                    };
                    (next, not_found, history.searching)
                };
                if let Some((archive, span, request)) = next {
                    archive.load(span.from_ms, span.to_ms, request);
                }
                if not_found {
                    self.history_none(direction);
                }
                self.history_refresh();
            }
            HistoryEvent::FilesChanged => self.history_files_changed(),
            HistoryEvent::Health => self.render_history(),
            HistoryEvent::Cleared(done) => {
                self.state.borrow_mut().history.moment.clear();
                self.toast(if done { CLEARED } else { NOT_CLEARED });
                self.history_files_changed();
            }
        }
    }

    /// Reads again, unless nothing may change by itself or nothing is seen.
    pub(super) fn history_files_changed(&self) {
        let still = {
            let state = self.state.borrow();
            state.freeze.frozen() || state.view.window != crate::demand::WindowState::Open
        };
        {
            let history = &mut self.state.borrow_mut().history;
            let now = history.now_ms();
            if let Some(state) = history.state.as_mut() {
                state.files_changed(now);
            }
        }
        if !still {
            self.history_refresh();
        }
    }
}

#[cfg(test)]
mod tests;
