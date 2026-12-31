//! The Time zones tab: the places, the selected moment, and what was typed or chosen.
//!
//! The seam: the window makes one [`ZonesPanel`] when it opens and drops it when it closes.
//! It is told when its tab is shown or hidden, on each minute tick while
//! [`ZonesPanel::wants_ticks`] is true (the moment is "now"), and when the settings change.
//! Esc asks [`ZonesPanel::escape`] first. It reaches the clock, the clipboard, the toast and
//! the settings only through [`ZonesHost`]; its Slint side is `ui/zones.slint`, whose globals
//! `ui/windows.slint` has to export.

mod dropdown;
mod view;
mod wiring;

#[cfg(test)]
mod render_tests;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::rc::Rc;

use jiff::Timestamp;
use jiff::civil::Time;
use jiff::tz::TimeZone;
use slint::ComponentHandle;
use tt_core::settings::{Converter, Place};

use crate::search::Entry;
use crate::ui::{ConverterWindow, ZoneCommand, ZonesData};
use crate::zones::{
    Places, Removed, Step, WorkHours, clock_time, copy_text, step, step_day, typed_moment,
};
use crate::{Answer, Choice};
use view::Shown;

pub(super) trait ZonesHost {
    /// Runs a callback of the panel's own so that a panic stops the module only.
    fn run(&self, work: &mut dyn FnMut());
    fn now(&self) -> Timestamp;
    fn local_zone(&self) -> TimeZone;
    /// The window has the keyboard.
    fn has_keyboard(&self) -> bool;
    /// Copies; the window shows `Copied …` or `Couldn't copy.` itself.
    fn copy(&self, text: String);
    /// A toast; with `action` (`Undo`) it stays 6 s and calls [`ZonesPanel::toast_action`].
    fn toast(&self, text: &str, action: &str);
    /// Saves a change of `[converter]`; [`ZonesPanel::settings_changed`] follows.
    fn change(&self, edit: Box<dyn FnOnce(&mut Converter)>);
    /// Call after [`ZonesPanel::wants_ticks`] may have changed.
    fn retime(&self);
}

/// Why the typed date and time are not applied yet.
enum Problem {
    Invalid(String),
    Choose(Box<Choice>),
}

struct State {
    ui: slint::Weak<ConverterWindow>,
    host: Rc<dyn ZonesHost>,
    places: Places,
    /// The places and home index last read from or written to the settings.
    stored: (Vec<Place>, u8),
    work: WorkHours,
    /// `None`: the moment is now and follows the clock.
    moment: Option<Timestamp>,
    /// With a problem, the moment that stays shown until it is solved.
    problem: Option<(Timestamp, Problem)>,
    /// Which place's clock the typed values mean; `None` is home.
    zone_in: Option<Place>,
    selected: usize,
    /// The date and time fields hold text that is not applied yet.
    dirty: [bool; 2],
    removed: Option<Removed>,
    /// After a day move: where it arrived and the clock time it was after.
    day_from: Option<(Timestamp, Time)>,
    results: Vec<Entry>,
    shown: Shown,
}

fn work_hours(stored: &Converter) -> WorkHours {
    WorkHours::new(stored.work_start.into(), stored.work_end.into()).unwrap_or_default()
}

impl State {
    fn moment(&self) -> Timestamp {
        match &self.problem {
            Some((held, _)) => *held,
            None => self.moment.unwrap_or_else(|| self.host.now()),
        }
    }

    /// The place of the `in` select: home unless another listed one was chosen.
    fn zone_in(&self) -> usize {
        self.zone_in
            .as_ref()
            .and_then(|chosen| self.places.list().iter().position(|p| p == chosen))
            .unwrap_or_else(|| self.places.home_index())
    }

    /// Forgets what was typed and not applied.
    fn drop_typed(&mut self) {
        self.problem = None;
        self.dirty = [false; 2];
        self.day_from = None;
    }

    fn move_to(&mut self, moment: Option<Timestamp>) {
        self.drop_typed();
        self.moment = moment;
    }

    fn move_by_day(&mut self, forward: bool) {
        let (from, home) = (self.moment(), self.places.home());
        let wanted = match self.day_from {
            Some((arrived, wanted)) if arrived == from => wanted,
            _ => clock_time(from, home),
        };
        let moved = step_day(from, forward, home, wanted);
        self.move_to(Some(moved));
        self.day_from = Some((moved, wanted));
    }

    /// Renders, and lets the window start or stop its minute timer.
    fn changed(&mut self) {
        self.render();
        self.host.retime();
    }

    /// The list or home changed: saved.
    fn persist(&mut self) {
        let list = self.places.list().to_vec();
        let home = u8::try_from(self.places.home_index()).unwrap_or(0);
        self.stored = (list.clone(), home);
        self.host.change(Box::new(move |settings| {
            settings.places = list;
            settings.home = home;
        }));
    }

    fn command(&mut self, command: ZoneCommand) {
        let by = |step_by: Step, state: &mut Self| {
            let moved = step(state.moment(), step_by, state.places.home());
            state.move_to(Some(moved));
        };
        match command {
            ZoneCommand::PreviousQuarter => by(Step::PreviousQuarter, self),
            ZoneCommand::NextQuarter => by(Step::NextQuarter, self),
            ZoneCommand::PreviousHour => by(Step::PreviousHour, self),
            ZoneCommand::NextHour => by(Step::NextHour, self),
            ZoneCommand::PreviousDay => self.move_by_day(false),
            ZoneCommand::NextDay => self.move_by_day(true),
            ZoneCommand::Now => self.move_to(None),
            ZoneCommand::SelectPrevious => self.selected = self.selected.saturating_sub(1),
            ZoneCommand::SelectNext => {
                self.selected = (self.selected + 1).min(self.places.list().len() - 1);
            }
            ZoneCommand::MoveUp => self.reorder(-1),
            ZoneCommand::MoveDown => self.reorder(1),
            ZoneCommand::SetHome => self.set_home(),
            ZoneCommand::Remove => self.remove(),
        }
        self.changed();
    }

    fn reorder(&mut self, by: isize) {
        let to = self.places.move_by(self.selected, by);
        if to != self.selected {
            self.selected = to;
            self.persist();
        }
    }

    fn set_home(&mut self) {
        if self.selected != self.places.home_index() {
            self.places.set_home(self.selected);
            self.zone_in = None;
            self.drop_typed();
            self.persist();
        }
    }

    fn remove(&mut self) {
        let Some(removed) = self.places.remove(self.selected) else {
            return;
        };
        if self.zone_in.as_ref() == Some(&removed.place) {
            self.zone_in = None;
            self.drop_typed();
        }
        self.selected = self.selected.min(self.places.list().len() - 1);
        self.persist();
        self.host
            .toast(&format!("Removed {}", removed.place.name), "Undo");
        self.removed = Some(removed);
    }

    fn undo(&mut self) {
        let Some(removed) = self.removed.take() else {
            return;
        };
        match self.places.undo(removed) {
            Ok(index) => {
                self.selected = index;
                self.persist();
                self.render();
            }
            Err(full) => self.host.toast(&full.to_string(), ""),
        }
    }

    /// A row or the axis was pointed at.
    fn pick(&mut self, row: i32, column: i32) {
        if let Ok(row) = usize::try_from(row) {
            self.selected = row.min(self.places.list().len() - 1);
        }
        let start = usize::try_from(column)
            .ok()
            .and_then(|column| self.shown.starts.get(column));
        if let Some(&start) = start {
            self.move_to(Some(start));
        }
        self.changed();
    }

    /// Enter or focus loss in the date or time field.
    fn commit(&mut self, ui: &ConverterWindow) {
        if self.dirty == [false; 2] {
            return;
        }
        let data = ui.global::<ZonesData<'_>>();
        let held = self.moment();
        let place = &self.places.list()[self.zone_in()];
        let answer = typed_moment(&data.get_date(), &data.get_time(), place, None);
        self.drop_typed();
        match answer {
            Ok(Answer::Ready(moment)) => self.moment = Some(moment),
            Ok(Answer::Choose(choice)) => {
                self.problem = Some((held, Problem::Choose(Box::new(choice))));
            }
            Err(reason) => self.problem = Some((held, Problem::Invalid(reason.to_string()))),
        }
        self.changed();
    }

    fn answer(&mut self, index: i32) {
        let Some((_, Problem::Choose(choice))) = &self.problem else {
            return;
        };
        let option = usize::try_from(index)
            .ok()
            .and_then(|i| choice.options.get(i));
        if let Some(instant) = option.map(|o| o.instant) {
            self.move_to(Some(instant));
            self.changed();
            self.focus_list();
        }
    }

    fn choose_zone(&mut self, index: i32) {
        let Some(place) = usize::try_from(index)
            .ok()
            .and_then(|i| self.places.list().get(i))
        else {
            return;
        };
        let home = place == self.places.home();
        self.zone_in = (!home).then(|| place.clone());
        self.drop_typed();
        self.changed();
    }

    fn copy(&self) {
        self.host.copy(copy_text(&self.places, self.moment()));
    }
}

pub(super) struct ZonesPanel {
    state: Rc<RefCell<State>>,
}

impl ZonesPanel {
    pub(super) fn new(ui: &ConverterWindow, stored: &Converter, host: Rc<dyn ZonesHost>) -> Self {
        let zone: TimeZone = host.local_zone();
        let places = Places::from_stored(stored.places.clone(), stored.home.into(), &zone);
        let state = Rc::new(RefCell::new(State {
            ui: ui.as_weak(),
            host: host.clone(),
            selected: places.home_index(),
            places,
            stored: (stored.places.clone(), stored.home),
            work: work_hours(stored),
            moment: None,
            problem: None,
            zone_in: None,
            dirty: [false; 2],
            removed: None,
            day_from: None,
            results: Vec::new(),
            shown: Shown::default(),
        }));
        ui.global::<ZonesData<'_>>()
            .set_rows(state.borrow().shown.model());
        wiring::wire(ui, &state, &host);
        Self { state }
    }

    pub(super) fn shown(&mut self) {
        let mut state = self.state.borrow_mut();
        state.dirty = [false; 2];
        state.close_overlays();
        state.render();
    }

    /// Closes the dropdown and the help popover.
    pub(super) fn close_overlays(&mut self) {
        self.state.borrow_mut().close_overlays();
    }

    /// Another tab is shown: close what is open.
    pub(super) fn hidden(&mut self) {
        let mut state = self.state.borrow_mut();
        state.dirty = [false; 2];
        state.close_overlays();
    }

    pub(super) fn tick(&mut self) {
        self.state.borrow_mut().render();
    }

    pub(super) fn wants_ticks(&self) -> bool {
        let state = self.state.borrow();
        state.moment.is_none() && state.problem.is_none()
    }

    pub(super) fn settings_changed(&mut self, stored: &Converter) {
        let mut state = self.state.borrow_mut();
        state.work = work_hours(stored);
        let seen = (stored.places.clone(), stored.home);
        if !stored.places.is_empty() && state.stored != seen {
            let zone = state.host.local_zone();
            state.places = Places::from_stored(seen.0.clone(), seen.1.into(), &zone);
            state.selected = state.selected.min(state.places.list().len() - 1);
            state.stored = seen;
        }
        state.render();
    }

    /// True when something open in the tab took the Esc.
    pub(super) fn escape(&mut self) -> bool {
        self.state.borrow_mut().escape()
    }

    pub(super) fn toast_action(&mut self) {
        self.state.borrow_mut().undo();
    }
}
